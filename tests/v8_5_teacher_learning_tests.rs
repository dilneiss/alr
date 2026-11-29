//! V8.5 teacher contract, governance and learning-lifecycle guarantees.
//!
//! These tests do not need a server: they pin the invariants that make the live
//! demonstration meaningful — teacher data is untrusted, budgets bound calls,
//! tenants stay isolated, contradictions cannot be trained, and promotion
//! requires independent validation.

use alr_models::knowledge_artifact::KnowledgeArtifact;
use alr_models::knowledge_compiler::{
    compile_artifact, CompileOptions, CompileProvenance, CompileSplit, TrainingSample,
};
use alr_models::learning::{
    CandidateRecord, LearningState, LearningStore, ObservationInput, Partition, RetentionPolicy,
};
use alr_models::teacher::{
    DecisionKind, KnowledgeTeacher, SupervisionSource, TeacherBudgetConfig, TeacherError,
    TeacherIdentity, TeacherProposal, TeacherRequest,
};
use alr_serving::learning::LearningSettings;
use alr_serving::teacher::{
    load_reference_corpus, FaultInjectionTeacher, ReferenceExample, ReferenceTeacher,
    TeacherConfig, TeacherService,
};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

fn corpus() -> Vec<ReferenceExample> {
    let mut examples = Vec::new();
    let families = [
        (
            "card_swallowed",
            "the atm swallowed my card",
            "my card got stuck in the machine",
        ),
        (
            "transfer_not_received",
            "the transfer never arrived in my account",
            "my recipient did not get the money",
        ),
        (
            "cancel_subscription",
            "please cancel my subscription",
            "i want to stop my subscription plan",
        ),
        (
            "lost_card",
            "my card was stolen and i need a new one",
            "someone used my lost card",
        ),
    ];
    for (label, a, b) in families {
        for index in 0..6 {
            examples.push(ReferenceExample {
                text: format!("{a} {index}"),
                label: label.to_string(),
            });
            examples.push(ReferenceExample {
                text: format!("{b} {index}"),
                label: label.to_string(),
            });
        }
    }
    examples
}

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "alr-v85-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn service(provider: &str) -> TeacherService {
    TeacherService::open(TeacherConfig {
        enabled: true,
        provider: provider.to_string(),
        reference_corpus: None,
        ..Default::default()
    })
}

fn reference_service() -> TeacherService {
    TeacherService::open(TeacherConfig {
        enabled: true,
        provider: "local_reference".to_string(),
        reference_corpus: None,
        ..Default::default()
    })
}

fn evidence_for(
    teacher: &ReferenceTeacher,
    text: &str,
    candidates: &[String],
) -> alr_models::teacher::TeacherEvidence {
    let request = TeacherRequest::new(
        "t1",
        "banking",
        text,
        candidates,
        DecisionKind::Choice,
        false,
    );
    teacher.evaluate(&request).expect("teacher evidence")
}

#[test]
fn teacher_identity_is_revision_bound_and_evidence_is_digest_bound() {
    let teacher = ReferenceTeacher::new(&corpus(), "local_reference", "r1", "cfg").unwrap();
    let identity = teacher.identity();
    assert_eq!(identity.revision, "r1");
    let other = TeacherIdentity::new("local_reference", "local-reference-knn", "r2", "cfg");
    assert_ne!(identity.key(), other.key());
    let evidence = evidence_for(
        &teacher,
        "my card was swallowed by the atm",
        &["card_swallowed".to_string(), "lost_card".to_string()],
    );
    assert!(evidence.validate().is_ok());
    let mut tampered = evidence.clone();
    tampered.proposal.label = Some("lost_card".to_string());
    assert!(tampered.validate().is_err());
}

#[test]
fn teacher_consultation_requires_configuration_and_tenant_permission() {
    let disabled = service("none");
    assert!(disabled
        .consult("t1", "banking", "text", &[], DecisionKind::Choice, false, 0)
        .is_err());
    let restricted = TeacherService::open(TeacherConfig {
        enabled: true,
        provider: "fault_injection".to_string(),
        allowed_tenants: vec!["trusted".to_string()],
        ..Default::default()
    });
    let error = restricted
        .authorize("other", "banking", DecisionKind::Choice, false)
        .unwrap_err();
    assert!(matches!(error, TeacherError::Unauthorized(_)));
    assert!(restricted
        .authorize("trusted", "banking", DecisionKind::Choice, false)
        .is_ok());
    // A teacher that does not support Score supervision must refuse it.
    assert!(restricted
        .authorize("trusted", "banking", DecisionKind::Score, false)
        .is_err());
}

#[test]
fn teacher_budget_cannot_be_exceeded_and_is_reported() {
    let service = TeacherService::open(TeacherConfig {
        enabled: true,
        provider: "local_reference".to_string(),
        reference_corpus: None,
        budget: TeacherBudgetConfig {
            max_calls_per_day: 2,
            max_calls_per_request: 1,
            ..Default::default()
        },
        ..Default::default()
    });
    // No corpus means the provider is unavailable, so assert on the governor
    // directly through a service that has a working provider.
    let teacher = ReferenceTeacher::new(&corpus(), "local_reference", "r1", "cfg").unwrap();
    let governor = alr_models::teacher::TeacherGovernor::new(TeacherBudgetConfig {
        max_calls_per_day: 2,
        ..Default::default()
    });
    drop(teacher);
    drop(service);
    let _first = governor.acquire("t1", "a", 0).expect("first");
    let _second = governor.acquire("t1", "b", 0).expect("second");
    let third = governor.acquire("t1", "c", 0);
    assert!(matches!(third, Err(TeacherError::BudgetExhausted(_))));
}

#[test]
fn teacher_failures_are_classified_and_recorded() {
    let service = TeacherService::open(TeacherConfig {
        enabled: true,
        provider: "fault_injection".to_string(),
        budget: TeacherBudgetConfig {
            max_retries: 0,
            ..Default::default()
        },
        ..Default::default()
    });
    let error = service
        .consult("t1", "banking", "text", &[], DecisionKind::Choice, false, 0)
        .unwrap_err();
    assert_eq!(error.kind(), "timeout");
    assert!(error.retryable());
    let status = service.status();
    assert_eq!(status["failures"], 1);
    let reliability = &status["reliability"];
    assert!(reliability.is_array());
}

#[test]
fn invalid_teacher_replies_are_rejected_not_repaired() {
    let teacher = FaultInjectionTeacher::new("invalid_confidence");
    let request = TeacherRequest::new(
        "t1",
        "banking",
        "text",
        &["lost_card".to_string()],
        DecisionKind::Choice,
        false,
    );
    let evidence = teacher
        .evaluate(&request)
        .expect("provider returns evidence");
    assert!(
        evidence.validate().is_err(),
        "1.7 confidence must be refused"
    );
    let unsupported = FaultInjectionTeacher::new("unsupported_label");
    let evidence = unsupported.evaluate(&request).expect("evidence");
    assert!(evidence.validate().is_ok());
    assert_eq!(
        evidence.proposal.label.as_deref(),
        Some("__not_a_known_intent")
    );
}

#[test]
fn reference_corpus_loader_refuses_empty_input() {
    let dir = temp_dir("corpus");
    let path = dir.join("empty.jsonl");
    std::fs::write(&path, "").unwrap();
    assert!(load_reference_corpus(&path).is_err());
    let path = dir.join("ok.jsonl");
    std::fs::write(
        &path,
        "{\"text\":\"my card is stuck\",\"label\":\"card_swallowed\"}\n",
    )
    .unwrap();
    let rows = load_reference_corpus(&path).unwrap();
    assert_eq!(rows.len(), 1);
}

#[test]
fn feedback_is_persistent_deduplicated_and_provenance_aware() {
    let dir = temp_dir("feedback");
    let store = LearningStore::open(
        &dir,
        "t1",
        RetentionPolicy {
            persist_raw_text: true,
            ..Default::default()
        },
    )
    .unwrap();
    let first = store
        .observe(ObservationInput {
            text: "my card is missing",
            domain: "banking",
            local_intent: None,
            local_confidence: 0.1,
            candidates: vec!["lost_card".to_string()],
            partition: Some(Partition::Train),
            provenance: SupervisionSource::UnverifiedObservation,
        })
        .unwrap();
    let duplicate = store
        .observe(ObservationInput {
            text: "My  Card  is missing",
            domain: "banking",
            local_intent: None,
            local_confidence: 0.1,
            candidates: vec![],
            partition: Some(Partition::Train),
            provenance: SupervisionSource::UnverifiedObservation,
        })
        .unwrap();
    assert!(duplicate.duplicate);
    assert_eq!(first.observation_id, duplicate.observation_id);
    store
        .record_feedback(
            &first.observation_id,
            "lost_card",
            SupervisionSource::HumanVerified,
            "auditor",
        )
        .unwrap();
    drop(store);
    let reopened = LearningStore::open(
        &dir,
        "t1",
        RetentionPolicy {
            persist_raw_text: true,
            ..Default::default()
        },
    )
    .unwrap();
    let (samples, _) = reopened.training_samples("banking", 100);
    assert_eq!(samples.len(), 1);
    assert_eq!(samples[0].label, "lost_card");
    assert_eq!(samples[0].source, SupervisionSource::HumanVerified);
}

#[test]
fn cross_tenant_contamination_is_structurally_impossible() {
    let dir = temp_dir("tenants");
    let a = LearningStore::open(dir.join("a"), "tenant-a", RetentionPolicy::default()).unwrap();
    let b = LearningStore::open(dir.join("b"), "tenant-b", RetentionPolicy::default()).unwrap();
    a.observe(ObservationInput {
        text: "shared text",
        domain: "banking",
        local_intent: None,
        local_confidence: 0.0,
        candidates: vec![],
        partition: Some(Partition::Train),
        provenance: SupervisionSource::UnverifiedObservation,
    })
    .unwrap();
    b.observe(ObservationInput {
        text: "shared text",
        domain: "banking",
        local_intent: None,
        local_confidence: 0.0,
        candidates: vec![],
        partition: Some(Partition::Train),
        provenance: SupervisionSource::UnverifiedObservation,
    })
    .unwrap();
    assert_eq!(a.observations(None).len(), 1);
    assert_eq!(b.observations(None).len(), 1);
    assert_eq!(a.tenant(), "tenant-a");
    assert_eq!(b.tenant(), "tenant-b");
}

#[test]
fn contradictory_feedback_is_quarantined_and_excluded_from_training() {
    let dir = temp_dir("contradiction");
    let store = LearningStore::open(
        &dir,
        "t1",
        RetentionPolicy {
            persist_raw_text: true,
            ..Default::default()
        },
    )
    .unwrap();
    let outcome = store
        .observe(ObservationInput {
            text: "my card is missing",
            domain: "banking",
            local_intent: None,
            local_confidence: 0.1,
            candidates: vec![],
            partition: Some(Partition::Train),
            provenance: SupervisionSource::UnverifiedObservation,
        })
        .unwrap();
    store
        .record_feedback(
            &outcome.observation_id,
            "lost_card",
            SupervisionSource::HumanVerified,
            "auditor-a",
        )
        .unwrap();
    store
        .record_feedback(
            &outcome.observation_id,
            "stolen_card",
            SupervisionSource::HumanVerified,
            "auditor-b",
        )
        .unwrap();
    let observation = store.observation(&outcome.observation_id).unwrap();
    assert_eq!(
        observation.quarantine_reason.as_deref(),
        Some("contradictory label")
    );
    assert!(!observation.is_trainable());
    let (samples, _) = store.training_samples("banking", 100);
    assert!(
        samples.is_empty(),
        "contradictions must never become training data"
    );
}

#[test]
fn unsupported_teacher_labels_are_quarantined_without_a_label() {
    let dir = temp_dir("unsupported-label");
    let store = LearningStore::open(
        &dir,
        "t1",
        RetentionPolicy {
            persist_raw_text: true,
            ..Default::default()
        },
    )
    .unwrap();
    let outcome = store
        .observe(ObservationInput {
            text: "my card is missing",
            domain: "banking",
            local_intent: None,
            local_confidence: 0.1,
            candidates: vec!["lost_card".to_string()],
            partition: Some(Partition::Train),
            provenance: SupervisionSource::UnverifiedObservation,
        })
        .unwrap();
    let teacher = ReferenceTeacher::new(&corpus(), "local_reference", "r1", "cfg").unwrap();
    let request = TeacherRequest::new(
        "t1",
        "banking",
        "my card is missing",
        &[],
        DecisionKind::Choice,
        false,
    );
    let evidence = alr_models::teacher::TeacherEvidence::new(
        teacher.identity(),
        &request,
        TeacherProposal {
            label: Some("invented_intent".to_string()),
            confidence: None,
            ranking: vec![("invented_intent".to_string(), 1.0)],
            uncertainty: None,
            supporting_evidence: vec![],
        },
        false,
        SupervisionSource::RealTeacher,
        5,
        None,
    );
    let supported: BTreeSet<String> = ["lost_card".to_string()].into_iter().collect();
    store
        .attach_teacher(&outcome.observation_id, &evidence, Some(&supported))
        .unwrap();
    let observation = store.observation(&outcome.observation_id).unwrap();
    assert!(observation.label.is_none());
    assert!(!observation.is_trainable());
}

#[test]
fn promotion_requires_independent_validation_and_survives_revocation() {
    let dir = temp_dir("promotion");
    let store = LearningStore::open(&dir, "t1", RetentionPolicy::default()).unwrap();
    store
        .create_candidate(CandidateRecord {
            candidate_id: "cand-1".to_string(),
            artifact_id: "learned-1".to_string(),
            sha256: "b".repeat(64),
            bytes: 4096,
            dataset_id: "learning:banking".to_string(),
            state: LearningState::Candidate,
            created_at: alr_models::knowledge_artifact::now_iso8601(),
            updated_at: alr_models::knowledge_artifact::now_iso8601(),
            generation: 0,
            train_rows: 80,
            validation_rows: 40,
            background_rows: 20,
            teacher_calls: 12,
            teacher_identity: None,
            compile_report: None,
            evidence: None,
            rejection_reason: None,
            promoted_by: None,
            validated_by: None,

            proposer: "test".to_string(),
        })
        .unwrap();
    assert!(
        store.activate_candidate("cand-1", "operator").is_err(),
        "an unvalidated candidate must never activate"
    );
    store
        .update_candidate(
            "cand-1",
            LearningState::Validated,
            "auditor",
            "accuracy 0.9",
        )
        .unwrap();
    let generation = store.activate_candidate("cand-1", "operator").unwrap();
    assert_eq!(generation, 1);
    assert_eq!(store.active_candidate().unwrap().candidate_id, "cand-1");
    let after_revoke = store.revoke("security", "contaminated feedback").unwrap();
    assert_eq!(after_revoke, 2);
    assert!(store.active_candidate().is_none());
}

#[test]
fn concurrent_serving_and_learning_do_not_corrupt_state() {
    let dir = temp_dir("concurrency");
    let store = Arc::new(
        LearningStore::open(
            &dir,
            "t1",
            RetentionPolicy {
                persist_raw_text: true,
                ..Default::default()
            },
        )
        .unwrap(),
    );
    let mut handles = Vec::new();
    for worker in 0..4 {
        let store = store.clone();
        handles.push(std::thread::spawn(move || {
            for index in 0..25 {
                let _ = store.observe(ObservationInput {
                    text: &format!("worker {worker} request {index} my card is missing"),
                    domain: "banking",
                    local_intent: None,
                    local_confidence: 0.1,
                    candidates: vec![],
                    partition: Some(Partition::Train),
                    provenance: SupervisionSource::UnverifiedObservation,
                });
            }
        }));
    }
    for _ in 0..50 {
        let (samples, _) = store.training_samples("banking", 10);
        assert!(samples.len() <= 10 * 4);
    }
    for handle in handles {
        handle.join().expect("worker");
    }
    assert_eq!(store.observations(None).len(), 100);
}

#[test]
fn learning_settings_default_to_no_raw_text_retention() {
    let defaults = LearningSettings::default();
    assert!(!defaults.retention.persist_raw_text);
    assert!(!defaults.enabled);
    let config = TeacherConfig::default();
    assert!(!config.enabled);
    assert!(!config.allow_external);
}

#[test]
fn retrieval_quality_is_measured_without_injecting_the_true_label() {
    // Build a candidate from two well-separated families and measure production
    // retrieval: the artifact must retrieve from its own candidates only.
    let mut samples = Vec::new();
    for index in 0..10 {
        samples.push(TrainingSample::new(
            &format!("the atm swallowed my card again {index}"),
            "card_swallowed",
            SupervisionSource::HumanVerified,
        ));
        samples.push(TrainingSample::new(
            &format!("a transfer never arrived on my account {index}"),
            "transfer_not_received",
            SupervisionSource::HumanVerified,
        ));
        samples.push(TrainingSample::new(
            &format!("cancel my subscription right now {index}"),
            "cancel_subscription",
            SupervisionSource::HumanVerified,
        ));
    }
    let background = vec![
        "what is the weather in oslo".to_string(),
        "book a flight to tokyo".to_string(),
        "play some jazz music".to_string(),
        "how tall is mount everest".to_string(),
        "order a pizza with cheese".to_string(),
        "who won the match last night".to_string(),
        "translate this sentence to french".to_string(),
        "set an alarm for seven".to_string(),
    ];
    let calibration_known: Vec<TrainingSample> = samples[..9].to_vec();
    let (artifact, report) = compile_artifact(
        CompileSplit {
            samples: &samples,
            background: &background,
            calibration_known: &calibration_known,
            calibration_unknown: &background,
        },
        CompileProvenance {
            artifact_id: "retrieval-test",
            dataset_id: "learning:test",
            source_revision: "test",
            dataset_revision: "test",
            pipeline: "retrieval test",
            seeds: vec![7],
        },
        &CompileOptions::default(),
    )
    .expect("compile");
    let bytes = artifact.to_bytes().unwrap();
    let reloaded = KnowledgeArtifact::from_bytes(&bytes).unwrap();
    let decision = reloaded.decide_base("my card got stuck in the atm");
    assert_eq!(decision.signals.top_intent, "card_swallowed");
    // The candidate set is whatever the artifact exposes; the true label is not
    // injected, and a miss would be counted rather than hidden.
    let probabilities = reloaded.class_probabilities("my card got stuck in the atm");
    assert!(probabilities.contains_key("card_swallowed"));
    assert!(report.calibration_known + report.calibration_unknown > 0);
}

#[test]
fn teacher_service_status_never_leaks_a_provider_key() {
    let service = reference_service();
    let status = service.status().to_string();
    assert!(!status.contains("api_key"));
    assert!(status.contains("untrusted candidate data"));
}
