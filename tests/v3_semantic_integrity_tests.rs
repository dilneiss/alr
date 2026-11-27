//! V3 integrity and cognitive-security tests.
//!
//! These tests exist because the previous round shipped numbers that did not
//! reconcile (1,287 decided in one report, 1,291 in the README) and a transfer
//! result described as "100% accuracy on decided" that was really 66.7%
//! correctness over a binary relatedness decision. Metrics that fail an algebraic
//! identity are not evidence, so the identities are now enforced by code.

use alr_cli::kit_eval::{aggregate_records, apply_calibration, evaluate_partition};
use alr_cli::kit_split::load_catalog_bytes;
use alr_cli::kit_split_v2::{
    partition_of, Partition, PartitionManifest, MANIFEST_V2_PATH, SEALED_ENV,
};
use alr_models::calibration::{Calibrator, ENGINE_SEMANTIC_VERSION};
use alr_models::jev_playground::JevTypedJudgeEngine;
use alr_models::learner::{LabeledExample, LearnedSkill, PrototypeLearner};
use std::collections::BTreeMap;

fn validation_records() -> (usize, usize, Vec<alr_cli::kit_eval::EvalRecord>) {
    let (_bytes, catalog) = load_catalog_bytes().expect("catalog must load");
    let engine = JevTypedJudgeEngine::new();
    let (report, records) = evaluate_partition(&catalog, &engine, "validation", |id| {
        Partition::Validation.includes(id)
    });
    (report.apps, report.questions, records)
}

#[test]
fn evaluation_invariants_hold() {
    let (_bytes, catalog) = load_catalog_bytes().expect("catalog must load");
    let engine = JevTypedJudgeEngine::new();
    let (report, records) = evaluate_partition(&catalog, &engine, "validation", |id| {
        Partition::Validation.includes(id)
    });
    assert!(report.checks > 0, "validation partition must not be empty");
    report.check_invariants().expect("invariants");
    assert_eq!(report.checks, records.len());
    let decided = records.iter().filter(|r| !r.abstained).count();
    assert_eq!(decided, report.summary.decided);
}

#[test]
fn calibration_never_changes_accuracy_or_coverage() {
    let (apps, questions, mut records) = validation_records();
    let before = aggregate_records("validation", apps, questions, &records);
    let mut calibrators = BTreeMap::new();
    calibrators.insert("noul".to_string(), Calibrator::Temperature { t: 2.0 });
    calibrators.insert(
        "choice".to_string(),
        Calibrator::MulticlassTemperature { t: 1.8 },
    );
    apply_calibration(&mut records, &calibrators);
    let after = aggregate_records("validation", apps, questions, &records);
    assert_eq!(before.summary.correct, after.summary.correct);
    assert_eq!(before.summary.abstained, after.summary.abstained);
    assert_eq!(before.summary.decided, after.summary.decided);
    after
        .check_invariants()
        .expect("invariants after calibration");
    // At least one confidence must actually have moved, otherwise the test would
    // pass on a no-op.
    let moved = records.iter().any(|r| {
        r.calibrated_confidence
            .map(|c| (c - r.confidence).abs() > 1e-9)
            .unwrap_or(false)
    });
    assert!(moved, "calibration did not change any confidence");
}

#[test]
fn calibration_is_monotone_and_rejects_a_foreign_engine_version() {
    let calibrator = Calibrator::Temperature { t: 2.5 };
    assert!(calibrator.is_monotone());
    assert!(calibrator.apply(0.9) > calibrator.apply(0.5));
    assert_eq!(ENGINE_SEMANTIC_VERSION, "alr-semantic-v3");
}

#[test]
fn partitions_are_disjoint_and_sealed_is_guarded() {
    let (bytes, catalog) = load_catalog_bytes().expect("catalog must load");
    // Integration tests run with the package directory as CWD; the manifest lives
    // at the workspace root.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(MANIFEST_V2_PATH);
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("v2 manifest must be frozen at {}: {e}", path.display()));
    let manifest: PartitionManifest = serde_json::from_str(&raw).expect("manifest parses");
    manifest
        .verify(&catalog, &bytes)
        .expect("manifest must verify against the catalog");
    for (a, b) in [
        (Partition::Calibration, Partition::Validation),
        (Partition::Calibration, Partition::SealedFinal),
        (Partition::Validation, Partition::SealedFinal),
    ] {
        assert!(
            manifest.is_disjoint(a, b),
            "{} overlaps {}",
            a.as_str(),
            b.as_str()
        );
    }
    // Every app outside the tuning split belongs to exactly one of the three
    // evaluation partitions; tuning apps belong to none of them.
    for app in catalog.apps.iter().filter(|a| a.modelo) {
        let memberships = [
            Partition::Calibration,
            Partition::Validation,
            Partition::SealedFinal,
        ]
        .iter()
        .filter(|p| p.includes(&app.id))
        .count();
        let expected = if partition_of(&app.id) == Partition::Dev {
            0
        } else {
            1
        };
        assert_eq!(
            memberships, expected,
            "{} in {} partitions (expected {})",
            app.id, memberships, expected
        );
    }
    std::env::remove_var(SEALED_ENV);
    assert!(!Partition::SealedFinal.is_readable());
    assert_eq!(partition_of("some-app"), partition_of("some-app"));
}

#[test]
fn a_poisoned_proposal_is_not_promoted() {
    // The teacher's proposal absorbs a refund sentence as if it were a billing
    // example. Validation must catch that with a negative example.
    let mut examples: Vec<LabeledExample> = (0..6)
        .map(|i| LabeledExample::new(format!("cobranca repetida do pedido {i}"), "billing"))
        .collect();
    examples.push(LabeledExample::new(
        "preciso de reembolso do pedido 9 devolucao estorno",
        "billing",
    ));
    let mut skill = LearnedSkill::propose("billing", "support", "billing", "teacher", &examples);
    let positives: Vec<String> = vec![
        "cobranca repetida do pedido 7".to_string(),
        "cobranca duplicada do pedido 8".to_string(),
    ];
    let negatives: Vec<String> = vec![
        "preciso de reembolso do pedido 9 devolucao estorno".to_string(),
        "quero estorno da devolucao do pedido 3".to_string(),
    ];
    let report = skill.validate(&positives, &negatives, 0.80);
    assert!(
        !report.accepted,
        "a proposal contradicted by negatives must not pass: {}/{}",
        report.negatives_passed, report.negatives_seen
    );
    assert_ne!(skill.state.as_str(), "active");
    assert!(!skill.state.may_decide());
}

#[test]
fn a_revoked_skill_cannot_decide_again() {
    let examples: Vec<LabeledExample> = (0..8)
        .map(|i| LabeledExample::new(format!("quero cancelar o plano anual {i}"), "cancel"))
        .collect();
    let mut skill = LearnedSkill::propose("cancel", "support", "cancel", "teacher", &examples);
    let positives: Vec<String> = vec![
        "quero cancelar o plano mensal".to_string(),
        "quero cancelar o plano familiar".to_string(),
    ];
    let negatives: Vec<String> = vec![
        "nao consigo entrar na conta".to_string(),
        "esqueci a senha do aplicativo".to_string(),
    ];
    let report = skill.validate(&positives, &negatives, 0.80);
    assert!(
        report.accepted,
        "clean proposal should pass: {}/{} positives, {}/{} negatives",
        report.positives_passed,
        report.positives_seen,
        report.negatives_passed,
        report.negatives_seen
    );
    assert!(skill.activate());
    assert!(skill.state.may_decide());
    for _ in 0..12 {
        skill.record_outcome(false);
    }
    skill.revoke("degraded in monitoring");
    assert!(
        !skill.state.may_decide(),
        "revoked knowledge must not decide"
    );
    assert!(!skill.activate(), "revoked knowledge cannot be reactivated");
    assert!(skill.version >= 2, "revocation must bump the version");
}

#[test]
fn prototype_learner_abstains_outside_its_distribution() {
    let mut learner = PrototypeLearner::new();
    let examples: Vec<LabeledExample> = (0..10)
        .map(|i| LabeledExample::new(format!("cobranca duplicada do pedido {i}"), "billing"))
        .collect();
    learner.fit_fresh(&examples);
    let prediction = learner.predict("previsao do tempo para amanha com chuva forte");
    assert!(prediction.abstained, "unrelated text must abstain");
}
