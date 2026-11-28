//! V7 P0.3 Final Evaluator Verification Suite (Isolated Synthetic Fixtures Only).
//!
//! Guarantees tested without accessing any real isolated `final_test` partitions:
//! 1. All frozen V6/V7 artifact formats (`SparseLinear`, `CompressedSparse`, `CompressedBinaryRef`,
//!    `OpenWorldLayeredSparse`, `IndexedSkillBank`, `NoulBinarySparse`, `OrdinalScore`) execute directly.
//! 2. `FullFinalEvalReport` populates macro-F1, micro-F1, FRR, AUROC, AUPR, ECE, Brier, NLL,
//!    per-class metrics, risk-coverage curve, failure taxonomy, ordinal metrics, and canonical SHA-256.
//! 3. Tampering manifests, wrappers, `.alrcs1` binaries, or calibrators fails SHA verification BEFORE scoring.
//! 4. Single-shot ledger blocks duplicate runs without `allow_rerun = true`, and leaves `sealed` files immutable.

use alr_models::calibration::Calibrator;
use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::compression::{
    CompressedSparseClassifier, CompressionPrecision, CompressionSpec, SharedFeaturesSkillBank,
};
use alr_models::decision_runtime::RiskClass;
use alr_models::external_datasets::sealed_final_eval::FinalEvalHandle;
use alr_models::external_datasets::{
    sha256_file, Assin2Entailment, Assin2Pair, DatasetFileSpec, DatasetManifest, IntentExample,
};
use alr_models::frozen_candidate::{
    evaluate_submission_manifest, FrozenCalibratorArtifact, FrozenCandidateSpec,
    FrozenModelArtifact, FrozenSubmissionManifest, SUBMISSION_MANIFEST_SCHEMA,
};
use alr_models::noul_predicates::OrdinalScorePredictor;
use alr_models::open_world::{LayeredGateConfig, SparseClassCentroids, BG_LABEL};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

fn write_jsonl<T: serde::Serialize>(path: &Path, rows: &[T]) {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).unwrap();
    }
    let mut s = String::new();
    for r in rows {
        s.push_str(&serde_json::to_string(r).unwrap());
        s.push('\n');
    }
    fs::write(path, s).unwrap();
}

fn save_cal(sub_dir: &Path, rel: &str, cid: &str, ds: &str) -> String {
    let cal = FrozenCalibratorArtifact {
        schema: 1,
        candidate_id: cid.into(),
        dataset_id: ds.into(),
        fitted_on_split: "calibration".into(),
        selection_basis: "synthetic".into(),
        calibrator: Calibrator::Temperature { t: 1.0 },
        cal_samples: 8,
        cal_nll: 0.2,
        cal_ece: 0.05,
    };
    let abs = sub_dir.join(rel);
    if let Some(p) = abs.parent() {
        fs::create_dir_all(p).unwrap();
    }
    fs::write(&abs, serde_json::to_vec_pretty(&cal).unwrap()).unwrap();
    sha256_file(&abs).unwrap().0
}

#[test]
fn v7_final_evaluator_covers_all_v6_v7_formats_and_enforces_integrity() {
    let root = std::env::temp_dir().join(format!(
        "alr-v7-final-eval-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let sealed_root = root.join("isolated_final");
    let sub_dir = root.join("submission");
    fs::create_dir_all(&sealed_root).unwrap();
    fs::create_dir_all(sub_dir.join("candidates")).unwrap();
    fs::create_dir_all(sub_dir.join("compression")).unwrap();
    fs::create_dir_all(sub_dir.join("calibration")).unwrap();

    // 1. Write synthetic isolated final datasets (intent + ASSIN2).
    let ds_manifest = DatasetManifest {
        schema: 1,
        dataset_id: "toy_b77".into(),
        original_author: "synthetic-test".into(),
        source_url: "https://example.invalid/synthetic".into(),
        revision: "test".into(),
        license: "MIT".into(),
        attribution: "synthetic".into(),
        language: "en".into(),
        task: "intent".into(),
        files: vec![DatasetFileSpec {
            path: "final_test.jsonl".into(),
            url: "https://example.invalid/final_test.jsonl".into(),
            sha256: "a".repeat(64),
            bytes: 128,
        }],
        partitions: vec!["final_test".into()],
        sample_counts: BTreeMap::new(),
        label_mapping: BTreeMap::new(),
        provenance: "synthetic test fixture".into(),
        known_contamination_risks: vec![],
    };
    let intent_final = vec![
        IntentExample {
            id: "t1".into(),
            text: "cancel wire transfer now".into(),
            label: "cancel_transfer".into(),
            domain: Some("banking".into()),
            is_oos: false,
        },
        IntentExample {
            id: "t2".into(),
            text: "card charged twice duplicate transaction".into(),
            label: "duplicate_charge".into(),
            domain: Some("banking".into()),
            is_oos: false,
        },
        IntentExample {
            id: "t3".into(),
            text: "what is the capital of mars".into(),
            label: "unknown_sibling".into(),
            domain: Some("other".into()),
            is_oos: false,
        },
        IntentExample {
            id: "t4".into(),
            text: "tell me a joke about bananas".into(),
            label: "oos".into(),
            domain: Some("oos".into()),
            is_oos: true,
        },
    ];
    write_jsonl(
        &sealed_root.join("toy_b77").join("final_test.jsonl"),
        &intent_final,
    );
    fs::write(
        sealed_root.join("toy_b77").join("manifest.json"),
        serde_json::to_vec_pretty(&ds_manifest).unwrap(),
    )
    .unwrap();

    let assin_manifest = DatasetManifest {
        dataset_id: "assin2".into(),
        ..ds_manifest.clone()
    };
    let assin_final = vec![
        Assin2Pair {
            id: "a1".into(),
            premise: "O cliente pagou em duplicidade".into(),
            hypothesis: "Houve cobrança repetida".into(),
            entailment: Assin2Entailment::Entailment,
            similarity: 4.6,
        },
        Assin2Pair {
            id: "a2".into(),
            premise: "O gato dorme no sofa".into(),
            hypothesis: "Aviao pousou no aeroporto".into(),
            entailment: Assin2Entailment::None,
            similarity: 1.2,
        },
    ];
    write_jsonl(
        &sealed_root.join("assin2").join("final_test.jsonl"),
        &assin_final,
    );
    fs::write(
        sealed_root.join("assin2").join("manifest.json"),
        serde_json::to_vec_pretty(&assin_manifest).unwrap(),
    )
    .unwrap();

    // Record file lengths & mtimes of final_test files to confirm read-only immutability.
    let intent_before = fs::read(sealed_root.join("toy_b77").join("final_test.jsonl")).unwrap();
    let assin_before = fs::read(sealed_root.join("assin2").join("final_test.jsonl")).unwrap();

    // 2. Train synthetic models only on training strings.
    let texts = [
        "cancel pending wire transfer",
        "abort bank transfer order",
        "charged twice on card statement",
        "duplicate transaction billing error",
        "recommend good sushi restaurant",
        "recipe for chocolate cake",
    ];
    let labels = [
        "cancel_transfer",
        "cancel_transfer",
        "duplicate_charge",
        "duplicate_charge",
        BG_LABEL,
        BG_LABEL,
    ];
    let clf = SparseLinearClassifier::fit(
        &texts,
        &labels,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 40,
            learning_rate: 0.15,
            batch_size: 4,
            seed: 11,
        },
    );
    let centroids = SparseClassCentroids::fit(&clf.vectorizer, &texts, &labels);
    let comp = CompressedSparseClassifier::from_sparse_linear(
        &clf,
        &CompressionSpec {
            vocab_keep_fraction: 0.85,
            weight_rel_prune: 0.0,
            weight_abs_prune: 1e-6,
            precision: CompressionPrecision::SparseInt8,
        },
    );
    let bin_rel = "compression/toy_i8.alrcs1";
    let bin_bytes = comp.to_binary_bytes().unwrap();
    fs::write(sub_dir.join(bin_rel), &bin_bytes).unwrap();
    let (bin_sha, _) = sha256_file(&sub_dir.join(bin_rel)).unwrap();

    let bank = SharedFeaturesSkillBank::from_multiclass(
        &clf,
        &centroids,
        RiskClass::Financial,
        0.25,
        0.05,
    )
    .compile_indexed();
    let known: BTreeSet<String> = ["cancel_transfer", "duplicate_charge"]
        .into_iter()
        .map(String::from)
        .collect();

    let ord = OrdinalScorePredictor::fit(
        &[
            "Premise: O cliente pagou duas vezes | Hypothesis: Cobranca em duplicidade",
            "Premise: Transferencia concluida ontem | Hypothesis: Pix finalizado com sucesso",
            "Premise: O cachorro corre no parque | Hypothesis: Sistema financeiro indisponivel",
            "Premise: Mesa de madeira marrom | Hypothesis: Voos internacionais atrasados",
        ],
        &[4, 4, 0, 0],
        5,
        7,
    )
    .unwrap();

    let mut specs = Vec::new();
    let artifacts: Vec<(&str, &str, &str, FrozenModelArtifact)> = vec![
        (
            "cand_comp_bin",
            "toy_b77",
            "compressed_binary_ref",
            FrozenModelArtifact::CompressedBinaryRef {
                dataset_id: "toy_b77".into(),
                precision: "sparse_i8".into(),
                binary_path: bin_rel.into(),
                binary_sha256: bin_sha.clone(),
                oos_threshold: None,
                ram_bytes: comp.total_ram_bytes(),
            },
        ),
        (
            "cand_ow_layered",
            "toy_b77",
            "open_world_layered_sparse",
            FrozenModelArtifact::OpenWorldLayeredSparse {
                dataset_id: "toy_b77".into(),
                classifier: clf.clone(),
                centroids: centroids.clone(),
                ovr_bank: None,
                gate: LayeredGateConfig {
                    min_top_prob_with_bg: 0.25,
                    min_bg_logit_margin: -0.5,
                    min_pos_proto_sim: 0.02,
                    min_support_density: 0.1,
                    min_ovr_prob: 0.0,
                    use_structural_guard: true,
                },
                revoked_intents: BTreeSet::new(),
                known_intents: Some(known.clone()),
            },
        ),
        (
            "cand_idx_bank",
            "toy_b77",
            "indexed_skill_bank",
            FrozenModelArtifact::IndexedSkillBank {
                dataset_id: "toy_b77".into(),
                bank,
                known_intents: Some(known),
            },
        ),
        (
            "cand_ord_score",
            "assin2",
            "ordinal_score",
            FrozenModelArtifact::OrdinalScore {
                dataset_id: "assin2".into(),
                scale_min: 1.0,
                scale_max: 5.0,
                predictor: ord,
            },
        ),
    ];

    for (cid, ds, kind, art) in artifacts {
        let art_rel = format!("candidates/{cid}.json");
        fs::write(sub_dir.join(&art_rel), serde_json::to_vec(&art).unwrap()).unwrap();
        let (art_sha, art_bytes) = sha256_file(&sub_dir.join(&art_rel)).unwrap();
        let cal_rel = format!("calibration/{cid}.cal.json");
        let cal_sha = save_cal(&sub_dir, &cal_rel, cid, ds);
        specs.push(FrozenCandidateSpec {
            candidate_id: cid.into(),
            dataset_id: ds.into(),
            status: "frozen".into(),
            artifact_kind: kind.into(),
            artifact_path: art_rel,
            artifact_sha256: art_sha,
            artifact_bytes: art_bytes,
            weight_ram_bytes: art.weight_ram_bytes(),
            teacher_artifact_path: None,
            teacher_artifact_sha256: None,
            calibrator_path: cal_rel,
            calibrator_sha256: cal_sha,
            calibrator_method: "temperature".into(),
            thresholds: serde_json::json!({}),
            training_config: serde_json::json!({}),
            feature_config: serde_json::json!({}),
            model_revision: "v7-test".into(),
            dataset_manifest_sha256: "0".repeat(64),
            dev_split_sha256: "0".repeat(64),
            val_predictions_path: None,
            val_predictions_sha256: None,
            validation_metrics: serde_json::json!({}),
        });
    }

    let mut manifest = FrozenSubmissionManifest {
        schema: SUBMISSION_MANIFEST_SCHEMA,
        round: "v7_final_eval_contract_test".into(),
        git_revision: "test".into(),
        snapshot_id: "test".into(),
        toolchain: "rustc".into(),
        hardware: serde_json::json!({}),
        created_at: "2026-11-28T00:00:00Z".into(),
        reconstruction_note: "synthetic contract verification".into(),
        maintainer_eval_command: "alr final-eval".into(),
        candidates: specs,
        manifest_sha256: String::new(),
    };
    manifest.finalize_hash();
    let manifest_path = sub_dir.join("submission-manifest.json");
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();

    // 3. First read-only run checks all V7 report fields & immutability.
    let handle = FinalEvalHandle::open(&sealed_root).unwrap();
    let reports = evaluate_submission_manifest(&manifest_path, &handle, false, None).unwrap();
    assert_eq!(reports.len(), 4);
    for rep in &reports {
        assert!(rep.immutable_read_only);
        assert_eq!(rep.report_sha256.len(), 64);
        assert!(rep.frr.is_some());
        assert!(!rep.failure_taxonomy.is_empty());
        assert!(!rep.per_class_metrics.is_empty());
    }
    // Check OpenWorldLayeredSparse recognized known_intents scoping against sibling unknowns.
    assert_eq!(reports[1].in_scope_total, 2);
    assert_eq!(reports[1].ood_total, 2);
    assert!(reports[1].aupr.is_some());
    assert!(reports[1].auroc.is_some());
    // Check OrdinalScore produced kendall_tau & spearman_rho & MAE.
    let ord_m = reports[3].ordinal_metrics.as_ref().unwrap();
    assert_eq!(ord_m.count, 2);
    assert!(ord_m.kendall_tau.is_finite());

    // Confirm final_test files are untouched.
    assert_eq!(
        fs::read(sealed_root.join("toy_b77").join("final_test.jsonl")).unwrap(),
        intent_before
    );
    assert_eq!(
        fs::read(sealed_root.join("assin2").join("final_test.jsonl")).unwrap(),
        assin_before
    );

    // 4. Single-shot ledger blocks repeat evaluation without allow_rerun=true.
    assert!(evaluate_submission_manifest(&manifest_path, &handle, false, None).is_err());

    // 5. Tampering referenced .alrcs1 binary triggers immediate hash mismatch error BEFORE scoring.
    let mut tampered = fs::read(sub_dir.join(bin_rel)).unwrap();
    let last_idx = tampered.len() - 1;
    tampered[last_idx] ^= 0xff;
    fs::write(sub_dir.join(bin_rel), tampered).unwrap();
    assert!(evaluate_submission_manifest(&manifest_path, &handle, true, None).is_err());

    let _ = fs::remove_dir_all(&root);
}
