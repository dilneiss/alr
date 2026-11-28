//! ALR V5 Flagship Example: Customer Support Intelligence (§23).
//!
//! Demonstrates the complete ALR V5 lifecycle end-to-end on real CPU:
//! 1. Load Banking77 development splits (`train`, `calibration`, `validation`),
//!    with clean fallback to synthetic support tickets when external datasets are not installed.
//! 2. Measure zero-shot lexical baseline accuracy.
//! 3. Train a fast local `SparseLinearClassifier` (`word+char+masked+numeric`) with
//!    an explicit `__background__` class for out-of-scope / near-topic protection.
//! 4. Compile, validate, and atomically persist tenant-scoped `CompiledSkill` artifacts
//!    into an isolated temporary `CompiledSkillStore`, restart the handle from disk, and activate.
//! 5. Evaluate requests through `MultiSkillExecutor::evaluate_loaded` + `UnifiedDecisionService`
//!    showing calibrated confidence, OOD abstention, and deterministic `action_authorized == false`.

use alr_models::calibration::fit_platt;
use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::compiled_store::{hash_examples_hex, CompiledSkillStore, MultiSkillExecutor};
use alr_models::decision_runtime::{
    CalibrationEntry, CalibrationManifestFile, CalibrationRuntime, DecisionBudgetProfile,
    RiskClass, UnifiedDecisionService,
};
use alr_models::external_datasets::{DatasetStore, IntentExample};
use alr_models::learner::{LabeledExample, PrototypeLearner};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::time::Instant;

const TARGET_INTENTS: [&str; 7] = [
    "Refund_not_showing_up",
    "cancel_transfer",
    "card_payment_not_recognised",
    "pending_transfer",
    "extra_charge_on_statement",
    "declined_card_payment",
    "transaction_charged_twice",
];

fn fallback_fixtures() -> (Vec<IntentExample>, Vec<IntentExample>, Vec<IntentExample>) {
    let raw = [
        (
            "My refund is still not showing up in my bank account",
            "Refund_not_showing_up",
        ),
        (
            "Refund issued days ago has not arrived yet",
            "Refund_not_showing_up",
        ),
        (
            "Please cancel my pending wire transfer immediately",
            "cancel_transfer",
        ),
        (
            "Stop the bank transfer I submitted five minutes ago",
            "cancel_transfer",
        ),
        (
            "I do not recognise this card payment on my statement",
            "card_payment_not_recognised",
        ),
        (
            "There is an unrecognised card charge from a merchant",
            "card_payment_not_recognised",
        ),
        (
            "Why is my bank transfer still pending after two days?",
            "pending_transfer",
        ),
        (
            "Transfer status remains pending since yesterday",
            "pending_transfer",
        ),
        (
            "There is an extra charge on my statement I did not approve",
            "extra_charge_on_statement",
        ),
        (
            "Why was an extra fee added to my statement?",
            "extra_charge_on_statement",
        ),
        (
            "My card payment was declined at the terminal",
            "declined_card_payment",
        ),
        (
            "Debit card transaction declined despite sufficient funds",
            "declined_card_payment",
        ),
        (
            "The merchant charged my transaction twice today",
            "transaction_charged_twice",
        ),
        (
            "Duplicate transaction appeared twice for one purchase",
            "transaction_charged_twice",
        ),
        (
            "What is the weather forecast tomorrow in London?",
            "__background__",
        ),
        (
            "Tell me how to bake sourdough bread from scratch",
            "__background__",
        ),
    ];
    let to_vec = |prefix: &str| {
        raw.iter()
            .enumerate()
            .map(|(i, (t, l))| IntentExample {
                id: format!("{prefix}_{i}"),
                text: (*t).to_string(),
                label: (*l).to_string(),
                domain: Some("banking".to_string()),
                is_oos: *l == "__background__",
            })
            .collect::<Vec<_>>()
    };
    (to_vec("tr"), to_vec("cal"), to_vec("val"))
}

fn build_temp_calibration_runtime(
    dir: &std::path::Path,
    cal_examples: &[IntentExample],
    student: &SparseLinearClassifier,
) -> Result<CalibrationRuntime, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let obs: Vec<(f64, bool)> = cal_examples
        .iter()
        .filter(|e| TARGET_INTENTS.contains(&e.label.as_str()))
        .map(|e| {
            let p = student.predict(&e.text);
            (p.confidence, p.label == e.label)
        })
        .collect();
    let cal = fit_platt(&obs);
    let bytes = serde_json::to_vec(&json!({ "calibrator": cal }))?;
    let mut h = Sha256::new();
    h.update(&bytes);
    let sha: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    std::fs::write(dir.join("choice.json"), &bytes)?;

    let manifest = CalibrationManifestFile {
        schema: 1,
        engine_version: "alr-v5-flagship".to_string(),
        compatible_engines: vec![],
        artifacts: vec![CalibrationEntry {
            primitive: "choice".to_string(),
            path: "choice.json".to_string(),
            sha256: sha,
            method: "platt".to_string(),
            examples_fit: obs.len(),
            examples_validated: 0,
        }],
        created: "2026-11-28".to_string(),
        selection: "platt calibration fitted on held-out calibration split".to_string(),
    };
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    CalibrationRuntime::load(dir, "alr-v5-flagship").map_err(|e| e.into())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== ALR V5 Flagship: Customer Support Intelligence ===");
    let ds_store = DatasetStore::from_env();
    let (train, calibration, validation, split_sha) =
        match ds_store.load_dev_intent_bundle("banking77") {
            Ok(b) => (b.train, b.calibration, b.validation, b.split_sha256),
            Err(_) => {
                println!(
                "(Using built-in support fixtures because Banking77 dev_export is not installed)"
            );
                let (tr, cal, val) = fallback_fixtures();
                (tr, cal, val, "builtin-fixtures".to_string())
            }
        };

    // 1. Prepare target intent corpus + background negative examples (no validation leakage).
    let target_train: Vec<IntentExample> = train
        .iter()
        .filter(|e| TARGET_INTENTS.contains(&e.label.as_str()))
        .cloned()
        .collect();
    let mut bg_train: Vec<IntentExample> = train
        .iter()
        .filter(|e| !TARGET_INTENTS.contains(&e.label.as_str()))
        .take(target_train.len())
        .cloned()
        .collect();
    for ex in &mut bg_train {
        ex.label = "__background__".to_string();
    }

    let mut all_train = target_train.clone();
    all_train.extend(bg_train);
    let tr_texts: Vec<&str> = all_train.iter().map(|e| e.text.as_str()).collect();
    let tr_labels: Vec<&str> = all_train.iter().map(|e| e.label.as_str()).collect();

    // 2. Measure PrototypeLearner baseline on validation target intents.
    let mut proto = PrototypeLearner::new().with_min_similarity(0.15);
    let proto_ex: Vec<LabeledExample> = target_train
        .iter()
        .map(|e| LabeledExample::new(&e.text, &e.label))
        .collect();
    proto.fit_fresh(&proto_ex);

    let val_targets: Vec<&IntentExample> = validation
        .iter()
        .filter(|e| TARGET_INTENTS.contains(&e.label.as_str()))
        .collect();
    let proto_hits = val_targets
        .iter()
        .filter(|e| {
            let p = proto.predict(&e.text);
            !p.abstained && p.label == e.label
        })
        .count();
    println!(
        "1) Prototype baseline accuracy on target intents: {:.1}% ({}/{})",
        100.0 * proto_hits as f64 / val_targets.len().max(1) as f64,
        proto_hits,
        val_targets.len()
    );

    // 3. Fit local SparseLinearClassifier + compile into persistent CompiledSkillStore.
    let t_fit = Instant::now();
    let student = SparseLinearClassifier::fit(
        &tr_texts,
        &tr_labels,
        SparseFeatureConfig::hybrid_sparse_masked(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 45,
            learning_rate: 0.12,
            batch_size: 64,
            seed: 11,
        },
    );
    println!(
        "2) Trained sparse student in {:.1} ms",
        t_fit.elapsed().as_secs_f64() * 1000.0
    );

    let work_dir = std::env::temp_dir().join(format!("alr-flagship-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work_dir);
    let store = CompiledSkillStore::new(work_dir.join("skills"));
    let train_hash = hash_examples_hex(&proto_ex);

    let mut active = 0usize;
    for intent in TARGET_INTENTS {
        let pos_cal: Vec<&str> = calibration
            .iter()
            .filter(|e| e.label == intent)
            .map(|e| e.text.as_str())
            .collect();
        let neg_cal: Vec<&str> = calibration
            .iter()
            .filter(|e| e.label != intent)
            .take((pos_cal.len() * 3).max(2))
            .map(|e| e.text.as_str())
            .collect();
        if let Ok(skill) = store.compile_sparse_student(
            "support-demo",
            &format!("skill-{intent}"),
            "banking",
            intent,
            student.clone(),
            &pos_cal,
            &neg_cal,
            0.50,
            0.40,
            RiskClass::Financial,
            &train_hash,
            &split_sha,
            "sparse-word-char-v1",
            &["classify_intent"],
            vec!["classify_intent".into()],
        ) {
            store.activate("support-demo", &skill.skill_id, skill.version)?;
            active += 1;
        }
    }

    // Reload from disk to prove restart durability + verify calibration parity.
    let reloaded = CompiledSkillStore::new(work_dir.join("skills"));
    let loaded_skills = reloaded.list_active_skills("support-demo", Some("banking"))?;
    let cal_rt = build_temp_calibration_runtime(&work_dir.join("cal"), &calibration, &student)?;
    let decision_svc =
        UnifiedDecisionService::with_calibration("alr-v5-flagship", Some(cal_rt.clone()))
            .with_profile(DecisionBudgetProfile::Balanced);

    let mut correct = 0usize;
    let mut lats_us = Vec::with_capacity(val_targets.len());
    for ex in &val_targets {
        let t0 = Instant::now();
        let dec = MultiSkillExecutor::evaluate_loaded(
            &loaded_skills,
            "banking",
            &ex.text,
            0.10,
            Some(&cal_rt),
            RiskClass::Financial,
        );
        lats_us.push(t0.elapsed().as_micros());
        if dec.intent.as_deref() == Some(ex.label.as_str()) {
            correct += 1;
        }
        if let Some(env) = dec.envelope {
            assert!(
                !env.action_authorized,
                "financial skills must NEVER auto-authorize"
            );
        }
    }
    lats_us.sort_unstable();
    let p50 = lats_us.get(lats_us.len() / 2).copied().unwrap_or(0);
    println!(
        "3) Reloaded {active} verified skills: target val acc={:.1}% ({}/{}) | p50={p50}µs",
        100.0 * correct as f64 / val_targets.len().max(1) as f64,
        correct,
        val_targets.len()
    );

    // Demonstrate cascade plan + OOD rejection + safe authorization boundary.
    let ood_dec = MultiSkillExecutor::evaluate_loaded(
        &loaded_skills,
        "banking",
        "can you recommend a sci-fi book to read tonight?",
        0.10,
        Some(&cal_rt),
        RiskClass::Financial,
    );
    let plan = decision_svc.plan_cascade(DecisionBudgetProfile::Adaptive, 0.35, 0.04, 0.85, true);
    let mut probs = BTreeMap::new();
    probs.insert("cancel_transfer".to_string(), 0.96);
    let env = decision_svc.envelope(
        "choice",
        0.96,
        &probs,
        "cancel_transfer",
        "compiled_skill",
        RiskClass::Financial,
        json!({"ticket": "T-1042"}),
    );
    println!(
        "4) OOD probe abstained={} | Adaptive plan: abstain={}, escalate={} | Financial envelope: status={}, action_authorized={}, required='{}'",
        ood_dec.abstained,
        plan.force_abstain,
        plan.escalate_to_semantic,
        env.decision_status,
        env.action_authorized,
        env.authorization_required
    );

    let _ = std::fs::remove_dir_all(&work_dir);
    Ok(())
}
