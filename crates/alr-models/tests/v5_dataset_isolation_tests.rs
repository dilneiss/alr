//! V5 evaluation isolation regression tests (§6).
//!
//! Verifies structurally that:
//! 1. Development runners (`DatasetStore::load_dev_intent_bundle`, `load_dev_assin2_bundle`)
//!    only load `train`, `calibration`, and `validation` and fail if any `final_test` / `test`
//!    file leaks into `dev_export`.
//! 2. `FinalEvalHandle::open` rejects paths inside `dev_export`.
//! 3. `DevDatasetBundle` and `FinalEvalHandle` IDs are strictly disjoint and adding/altering
//!    `final_test.jsonl` cannot alter dev exports or all-partition dev loaders.
//! 4. Unlabeled final inputs expose zero label / similarity / entailment fields.
//! 5. Final evaluation scoring does not echo test labels and does not mutate learning stores
//!    (`BoundedExampleStore` / `PrototypeLearner`) or `CompiledSkillStore`.
//! 6. Cached embeddings omit label strings and teacher/skill learning never consumes `final_test`.

use alr_models::compiled_store::CompiledSkillStore;
use alr_models::external_datasets::sealed_final_eval::{
    FinalEvalHandle, UnlabeledAssin2Item, UnlabeledEvalItem,
};
use alr_models::external_datasets::{
    Assin2Entailment, Assin2Pair, DatasetFileSpec, DatasetManifest, DatasetStore, IntentExample,
    DATASET_MANIFEST_SCHEMA,
};
use alr_models::learner::{LabeledExample, PrototypeLearner};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn temp_dir(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir =
        std::env::temp_dir().join(format!("alr-v5-iso-{name}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn mock_manifest(dataset_id: &str) -> DatasetManifest {
    let mut counts = BTreeMap::new();
    counts.insert("train".into(), serde_json::json!(4));
    DatasetManifest {
        schema: DATASET_MANIFEST_SCHEMA,
        dataset_id: dataset_id.to_string(),
        original_author: "Test Fixture".into(),
        source_url: "https://example.invalid/dataset".into(),
        revision: "fixture-rev-1".into(),
        license: "CC-BY-4.0".into(),
        attribution: "Fixture".into(),
        language: "en".into(),
        task: "intent_classification".into(),
        files: vec![DatasetFileSpec {
            path: "train.csv".into(),
            url: "https://example.invalid/train.csv".into(),
            sha256: "0".repeat(64),
            bytes: 123,
        }],
        partitions: vec![
            "train".into(),
            "calibration".into(),
            "validation".into(),
            "final_test".into(),
        ],
        sample_counts: counts,
        label_mapping: BTreeMap::new(),
        provenance: "synthetic isolation test fixture".into(),
        known_contamination_risks: vec![],
    }
}

fn write_jsonl<T: Serialize>(path: &Path, rows: &[T]) {
    let mut buf = String::new();
    for r in rows {
        buf.push_str(&serde_json::to_string(r).unwrap());
        buf.push('\n');
    }
    std::fs::write(path, buf).unwrap();
}

fn write_fixture_store(root: &Path, final_root: &Path) -> DatasetStore {
    let store = DatasetStore::new(root, final_root);
    let manifest = mock_manifest("mockbank");
    std::fs::create_dir_all(store.manifests_dir()).unwrap();
    std::fs::write(
        store.manifests_dir().join("mockbank.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let dev_dir = store.dev_export_dir("mockbank");
    std::fs::create_dir_all(&dev_dir).unwrap();
    std::fs::write(
        dev_dir.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let train = vec![
        IntentExample {
            id: "tr_1".into(),
            text: "refund missing".into(),
            label: "refund".into(),
            domain: Some("bank".into()),
            is_oos: false,
        },
        IntentExample {
            id: "tr_2".into(),
            text: "card declined".into(),
            label: "declined".into(),
            domain: Some("bank".into()),
            is_oos: false,
        },
    ];
    let cal = vec![IntentExample {
        id: "cal_1".into(),
        text: "cancel card".into(),
        label: "declined".into(),
        domain: Some("bank".into()),
        is_oos: false,
    }];
    let val = vec![IntentExample {
        id: "val_1".into(),
        text: "where is refund".into(),
        label: "refund".into(),
        domain: Some("bank".into()),
        is_oos: false,
    }];
    write_jsonl(&dev_dir.join("train.jsonl"), &train);
    write_jsonl(&dev_dir.join("calibration.jsonl"), &cal);
    write_jsonl(&dev_dir.join("validation.jsonl"), &val);

    let fin_dir = final_root.join("mockbank");
    std::fs::create_dir_all(&fin_dir).unwrap();
    std::fs::write(
        fin_dir.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    let final_rows = vec![
        IntentExample {
            id: "fin_1".into(),
            text: "sealed secret refund label text".into(),
            label: "SEALED_UNIQUE_LABEL_DO_NOT_LEAK".into(),
            domain: Some("bank".into()),
            is_oos: false,
        },
        IntentExample {
            id: "fin_2".into(),
            text: "what is your favorite movie".into(),
            label: "oos".into(),
            domain: Some("oos".into()),
            is_oos: true,
        },
    ];
    write_jsonl(&fin_dir.join("final_test.jsonl"), &final_rows);

    // ASSIN2 fixture in same isolated final dir.
    let assin_dev = store.dev_export_dir("assin2");
    std::fs::create_dir_all(&assin_dev).unwrap();
    let assin_manifest = mock_manifest("assin2");
    std::fs::write(
        assin_dev.join("manifest.json"),
        serde_json::to_vec_pretty(&assin_manifest).unwrap(),
    )
    .unwrap();
    let p_dev = vec![Assin2Pair {
        id: "a_tr_1".into(),
        premise: "Um cachorro corre".into(),
        hypothesis: "Um animal corre".into(),
        entailment: Assin2Entailment::Entailment,
        similarity: 4.5,
    }];
    write_jsonl(&assin_dev.join("train.jsonl"), &p_dev);
    write_jsonl(&assin_dev.join("calibration.jsonl"), &p_dev);
    write_jsonl(&assin_dev.join("validation.jsonl"), &p_dev);

    let assin_fin = final_root.join("assin2");
    std::fs::create_dir_all(&assin_fin).unwrap();
    write_jsonl(
        &assin_fin.join("final_test.jsonl"),
        &[Assin2Pair {
            id: "a_fin_1".into(),
            premise: "O homem dorme".into(),
            hypothesis: "Uma pessoa descansa".into(),
            entailment: Assin2Entailment::Entailment,
            similarity: 4.2,
        }],
    );

    store
}

#[test]
fn dev_loader_excludes_final_data_and_blocks_leaked_final_files() {
    let root = temp_dir("dev-only");
    let final_root = temp_dir("final-only");
    let store = write_fixture_store(&root, &final_root);

    let bundle = store.load_dev_intent_bundle("mockbank").unwrap();
    assert_eq!(bundle.train.len(), 2);
    assert_eq!(bundle.calibration.len(), 1);
    assert_eq!(bundle.validation.len(), 1);
    let dev_ids: BTreeSet<&str> = bundle
        .train
        .iter()
        .chain(bundle.calibration.iter())
        .chain(bundle.validation.iter())
        .map(|e| e.id.as_str())
        .collect();
    assert!(!dev_ids.contains("fin_1"));
    assert!(!dev_ids.contains("fin_2"));

    // All serialized dev fields cannot mention sealed label or final IDs.
    let bundle_json = serde_json::to_string(&bundle).unwrap();
    assert!(!bundle_json.contains("SEALED_UNIQUE_LABEL_DO_NOT_LEAK"));
    assert!(!bundle_json.contains("fin_1"));

    // Dropping final_test.jsonl inside dev_export causes dev loader to error cleanly.
    let leaked_path = store.dev_export_dir("mockbank").join("final_test.jsonl");
    std::fs::write(&leaked_path, "{}\n").unwrap();
    assert!(store.load_dev_intent_bundle("mockbank").is_err());
    std::fs::remove_file(&leaked_path).unwrap();

    // FinalEvalHandle refuses dev_export paths by construction.
    assert!(FinalEvalHandle::open(store.dev_export_dir("mockbank")).is_err());

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&final_root);
}

#[test]
fn final_eval_inputs_omit_labels_and_scoring_does_not_mutate_learning_or_skills() {
    let root = temp_dir("dev-score");
    let final_root = temp_dir("final-score");
    let skill_dir = temp_dir("skills");
    let store = write_fixture_store(&root, &final_root);
    let bundle = store.load_dev_intent_bundle("mockbank").unwrap();

    // Fit learner strictly on dev train partition.
    let mut learner = PrototypeLearner::new();
    let train_ex: Vec<LabeledExample> = bundle
        .train
        .iter()
        .map(|e| LabeledExample::new(&e.text, &e.label))
        .collect();
    learner.fit_fresh(&train_ex);
    let learner_before = serde_json::to_string(&learner).unwrap();

    let skill_store = CompiledSkillStore::new(&skill_dir);
    assert!(skill_store
        .list_active_skills("default", None)
        .unwrap()
        .is_empty());

    // FinalEvalHandle exposes strictly unlabeled inputs (compile-time & serialized JSON check).
    let handle = FinalEvalHandle::open(&final_root).unwrap();
    let unlabeled_intent: Vec<UnlabeledEvalItem> =
        handle.unlabeled_intent_inputs("mockbank").unwrap();
    let unlabeled_assin: Vec<UnlabeledAssin2Item> = handle.unlabeled_assin2_inputs().unwrap();
    assert_eq!(unlabeled_intent.len(), 2);
    assert_eq!(unlabeled_assin.len(), 1);
    let intent_dbg = format!("{unlabeled_intent:?}");
    assert!(!intent_dbg.contains("SEALED_UNIQUE_LABEL_DO_NOT_LEAK"));
    assert!(!intent_dbg.contains("is_oos"));
    assert!(!intent_dbg.contains("oos"));
    let assin_dbg = format!("{unlabeled_assin:?}");
    assert!(!assin_dbg.contains("Entailment"));
    assert!(!assin_dbg.contains("4.2"));

    // Simulate candidate inference over unlabeled items ONLY, then score read-only.
    let mut preds = BTreeMap::new();
    for item in &unlabeled_intent {
        let p = learner.predict(&item.text);
        preds.insert(
            item.id.clone(),
            if p.abstained { None } else { Some(p.label) },
        );
    }
    let score = handle.score_intent_predictions("mockbank", &preds).unwrap();
    let score_json = serde_json::to_string(&score).unwrap();
    assert!(!score_json.contains("SEALED_UNIQUE_LABEL_DO_NOT_LEAK"));

    // Scoring did NOT modify learner state or skill store state.
    let learner_after = serde_json::to_string(&learner).unwrap();
    assert_eq!(learner_before, learner_after);
    assert!(skill_store
        .list_active_skills("default", None)
        .unwrap()
        .is_empty());

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&final_root);
    let _ = std::fs::remove_dir_all(&skill_dir);
}

#[test]
fn dev_assin2_and_workspace_datasets_are_isolated_from_final_eval() {
    let root = temp_dir("dev-assin");
    let final_root = temp_dir("final-assin");
    let store = write_fixture_store(&root, &final_root);
    let assin_dev = store.load_dev_assin2_bundle().unwrap();
    assert_eq!(assin_dev.train.len(), 1);
    assert_ne!(assin_dev.train[0].id, "a_fin_1");
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&final_root);

    // Also verify real workspace dev exports when present on disk: zero test files inside
    // data/datasets/dev_export and zero `label` fields in embedding caches.
    let real_store = DatasetStore::from_env();
    for ds in ["banking77", "clinc150"] {
        let dev_dir = real_store.dev_export_dir(ds);
        if dev_dir.join("manifest.json").is_file() {
            let bundle = real_store.load_dev_intent_bundle(ds).unwrap();
            bundle.verify_disjoint().unwrap();
            let cache_path = dev_dir.join("e5_small_dev_cache.json");
            if cache_path.is_file() {
                let raw = std::fs::read_to_string(&cache_path).unwrap();
                let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
                assert!(val.get("vectors").is_some());
                assert!(val.get("labels").is_none());
                assert_eq!(
                    val["split_sha256"].as_str(),
                    Some(bundle.split_sha256.as_str())
                );
            }
        }
    }
}
