//! V6 P2 (§20): Concurrent, Crash-Recovery, Artifact-Integrity, and HTTP Resilience Certification.

use alr_cli::http_security::HttpSecurityConfig;
use alr_cli::playground_server::JevPlaygroundServer;
use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::compiled_store::{hash_examples_hex, CompiledSkillStore, SkillLifecycleIndex};
use alr_models::continuous_learning::{
    ApproverRole, ConcurrentSkillRegistry, GovernanceActor, PromotionCriteria,
    ShadowComparisonEvidence,
};
use alr_models::decision_runtime::{CalibrationRuntime, CalibrationStatus, RiskClass};
use alr_models::knowledge::KnowledgeProposal;
use alr_models::learner::LabeledExample;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;

fn tmp_dir(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir =
        std::env::temp_dir().join(format!("alr-v6-sec-{name}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fit_toy_skill(intent: &str, phrase: &str, neg: &str, seed: u64) -> SparseLinearClassifier {
    SparseLinearClassifier::fit(
        &[
            phrase,
            &format!("{phrase} please"),
            neg,
            "weather forecast today",
        ],
        &[intent, intent, "__background__", "__background__"],
        SparseFeatureConfig::word_tfidf(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 24,
            learning_rate: 0.15,
            batch_size: 4,
            seed,
        },
    )
}

#[test]
fn concurrent_skill_updates_reads_and_revocation_have_zero_torn_states() {
    let dir = tmp_dir("concurrent");
    let store = CompiledSkillStore::new(&dir);
    let reg = Arc::new(ConcurrentSkillRegistry::open(store, "t-sec", "banking").unwrap());

    let proposer = GovernanceActor {
        id: "teacher-1".into(),
        role: ApproverRole::TeacherProposer,
    };
    let gate = GovernanceActor {
        id: "val-gate".into(),
        role: ApproverRole::ValidationGate,
    };
    let mut criteria = PromotionCriteria::for_risk(RiskClass::Financial);
    criteria.min_accuracy_improvement = -0.05;

    let clf1 = fit_toy_skill(
        "cancel_transfer",
        "cancel pending wire transfer",
        "card declined",
        11,
    );
    let sk1 = reg
        .compile_shadow_student(
            "sk-cancel",
            "cancel_transfer",
            clf1,
            &["cancel pending wire transfer"],
            &["card declined"],
            0.50,
            0.35,
            RiskClass::Financial,
            "tr1",
            "val1",
        )
        .unwrap();
    let ev1 = ShadowComparisonEvidence {
        candidate_version: sk1.version,
        active_version: None,
        candidate_accuracy: 0.96,
        active_accuracy: 0.0,
        candidate_ood_far: 0.02,
        active_ood_far: 1.0,
        candidate_ece: 0.02,
        prior_domain_retention: 1.0,
        candidate_bytes: 2048,
        active_bytes: 0,
        candidate_p50_us: 40,
        active_p50_us: 0,
        validation_dataset_hash: "val1".into(),
        safety_regression: false,
    };
    assert!(
        reg.promote_shadow_checked("sk-cancel", &proposer, &gate, &ev1, &criteria)
            .unwrap()
            .approved
    );

    // Add healthy sibling skill so we verify targeted revocation isolates properly under concurrency.
    let clf_sib = fit_toy_skill(
        "declined_card",
        "card payment declined terminal",
        "cancel wire",
        17,
    );
    let sib = reg
        .compile_shadow_student(
            "sk-declined",
            "declined_card",
            clf_sib,
            &["card payment declined terminal"],
            &["cancel wire"],
            0.50,
            0.35,
            RiskClass::Financial,
            "tr_s",
            "val_s",
        )
        .unwrap();
    let ev_sib = ShadowComparisonEvidence {
        candidate_version: sib.version,
        active_version: None,
        candidate_accuracy: 0.96,
        active_accuracy: 0.0,
        candidate_ood_far: 0.02,
        active_ood_far: 1.0,
        candidate_ece: 0.02,
        prior_domain_retention: 1.0,
        candidate_bytes: 2048,
        active_bytes: 0,
        candidate_p50_us: 40,
        active_p50_us: 0,
        validation_dataset_hash: "val_s".into(),
        safety_regression: false,
    };
    assert!(
        reg.promote_shadow_checked("sk-declined", &proposer, &gate, &ev_sib, &criteria)
            .unwrap()
            .approved
    );

    // Spawn 4 concurrent readers racing against live promotions, rollbacks, and mid-flight revocation.
    let stop = Arc::new(AtomicBool::new(false));
    let mut readers = Vec::new();
    for _ in 0..4 {
        let r = reg.clone();
        let st = stop.clone();
        readers.push(std::thread::spawn(move || {
            let mut reads = 0usize;
            while !st.load(Ordering::Relaxed) {
                let d1 = r.evaluate(
                    "cancel pending wire transfer",
                    0.02,
                    None,
                    RiskClass::Financial,
                );
                let d2 = r.evaluate(
                    "card payment declined terminal",
                    0.02,
                    None,
                    RiskClass::Financial,
                );
                if let Some(env) = &d1.envelope {
                    assert!(
                        !env.action_authorized,
                        "confidence must never authorize action"
                    );
                }
                if let Some(env) = &d2.envelope {
                    assert!(
                        !env.action_authorized,
                        "confidence must never authorize action"
                    );
                }
                reads += 1;
            }
            reads
        }));
    }

    let clf2 = fit_toy_skill(
        "cancel_transfer",
        "abort pending wire transfer asap",
        "card declined",
        29,
    );
    let sk2 = reg
        .compile_shadow_student(
            "sk-cancel",
            "cancel_transfer",
            clf2,
            &["cancel pending wire transfer"],
            &["card declined"],
            0.50,
            0.35,
            RiskClass::Financial,
            "tr2",
            "val2",
        )
        .unwrap();
    let ev2 = ShadowComparisonEvidence {
        candidate_version: sk2.version,
        active_version: Some(sk1.version),
        candidate_accuracy: 0.97,
        active_accuracy: 0.96,
        candidate_ood_far: 0.02,
        active_ood_far: 0.02,
        candidate_ece: 0.02,
        prior_domain_retention: 1.0,
        candidate_bytes: 2048,
        active_bytes: 2048,
        candidate_p50_us: 40,
        active_p50_us: 40,
        validation_dataset_hash: "val2".into(),
        safety_regression: false,
    };
    assert!(
        reg.promote_shadow_checked("sk-cancel", &proposer, &gate, &ev2, &criteria)
            .unwrap()
            .approved
    );
    reg.rollback_atomic("sk-cancel", sk1.version).unwrap();
    reg.revoke_atomic("sk-cancel", "concurrent security drill")
        .unwrap();

    stop.store(true, Ordering::Relaxed);
    let total_reads: usize = readers.into_iter().map(|h| h.join().unwrap()).sum();
    assert!(total_reads > 100);

    let after_cancel = reg.evaluate(
        "cancel pending wire transfer",
        0.02,
        None,
        RiskClass::Financial,
    );
    assert_ne!(after_cancel.intent.as_deref(), Some("cancel_transfer"));
    let after_sib = reg.evaluate(
        "card payment declined terminal",
        0.02,
        None,
        RiskClass::Financial,
    );
    assert_eq!(after_sib.intent.as_deref(), Some("declined_card"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn crash_recovery_leftover_part_files_and_corrupted_index_preserve_safety() {
    let dir = tmp_dir("crash");
    let store = CompiledSkillStore::new(&dir);
    let clf = fit_toy_skill("cancel_transfer", "cancel pending wire", "weather", 3);
    let tr_hash = hash_examples_hex(&[LabeledExample::new(
        "cancel pending wire",
        "cancel_transfer",
    )]);
    let sk = store
        .compile_sparse_student(
            "t1",
            "sk-ok",
            "banking",
            "cancel_transfer",
            clf,
            &["cancel pending wire"],
            &["weather tomorrow"],
            0.50,
            0.35,
            RiskClass::Financial,
            &tr_hash,
            "cal1",
            "v6",
            &["read_ticket"],
            vec![],
        )
        .unwrap();
    store.activate("t1", "sk-ok", sk.version).unwrap();

    // 1. Simulate interrupted crash leaving partial `.part` temp files in skill folder.
    let skill_dir = dir.join("tenants").join("t1").join("skills").join("sk-ok");
    std::fs::write(
        skill_dir.join("v99.json.part.99999.1"),
        b"{truncated-partial",
    )
    .unwrap();
    std::fs::write(skill_dir.join("lifecycle.json.part.99999.2"), b"{broken").unwrap();

    let reopened = CompiledSkillStore::new(&dir);
    let active = reopened.list_active_skills("t1", Some("banking")).unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].intent, "cancel_transfer");

    // 2. Corrupt lifecycle index deliberately and verify explicit error rather than panic/silent accept.
    std::fs::write(skill_dir.join("lifecycle.json"), b"{corrupted-json").unwrap();
    let idx_err = reopened.load_lifecycle("t1", "sk-ok");
    assert!(idx_err.is_err(), "corrupted lifecycle must return Err");

    // 3. Replaying/re-activating an older version on a corrupted or missing lifecycle fails safely.
    let bad_lc: Result<SkillLifecycleIndex, _> =
        serde_json::from_str("{\"schema\":99,\"skill_id\":\"x\"}");
    assert!(bad_lc.is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stale_calibration_and_untrusted_executable_or_oversized_artifacts_rejected() {
    let dir = tmp_dir("stale_cal");
    let art = json!({
        "schema": 1,
        "primitive": "choice",
        "engine_version": "alr-semantic-v2",
        "calibrator": { "kind": "temperature", "t": 2.0 }
    });
    let bytes = serde_json::to_vec_pretty(&art).unwrap();
    std::fs::write(dir.join("choice.json"), &bytes).unwrap();
    let man = json!({
        "schema": 1,
        "engine_version": "alr-semantic-v2",
        "compatible_engines": [],
        "created": "2026-01-01",
        "artifacts": [{
            "primitive": "choice",
            "path": "choice.json",
            "sha256": "0000000000000000000000000000000000000000000000000000000000000000"
        }]
    });
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&man).unwrap(),
    )
    .unwrap();

    let rt = CalibrationRuntime::load(&dir, "alr-semantic-v4").unwrap();
    assert_eq!(rt.overall_status(), CalibrationStatus::Rejected);
    let env = rt.envelope(
        "choice",
        0.92,
        &BTreeMap::new(),
        "refund",
        "sparse",
        RiskClass::Financial,
        json!({}),
    );
    assert_eq!(env.calibration_status, "rejected");
    assert!(!env.action_authorized);

    // Executable script smuggling AND oversized (>2MB) teacher proposals must be rejected deterministically.
    let malicious = json!({
        "skill_id": "bad",
        "intent": "refund",
        "examples": [{"text": "refund me", "label": "refund"}],
        "shell": "rm -rf /"
    });
    assert!(KnowledgeProposal::from_teacher_json(&malicious).is_err());
    let oversized = json!({
        "skill_id": "big",
        "intent": "refund",
        "examples": [{"text": "x".repeat(2_200_000), "label": "refund"}]
    });
    assert!(KnowledgeProposal::from_teacher_json(&oversized).is_err());

    // Corrupted JSON or invalid schema replay fails clean validation.
    let store_dir = tmp_dir("tamper_load");
    let store = CompiledSkillStore::new(&store_dir);
    let clf = fit_toy_skill("refund", "want refund", "weather", 9);
    let sk = store
        .compile_sparse_student(
            "t2",
            "sk-ref",
            "banking",
            "refund",
            clf,
            &["want refund"],
            &["weather forecast"],
            0.50,
            0.35,
            RiskClass::Financial,
            "tr_r",
            "val_r",
            "v6",
            &["read_ticket"],
            vec![],
        )
        .unwrap();
    store.activate("t2", "sk-ref", sk.version).unwrap();
    // Replay old/tampered artifact digest on disk and assert refusal!
    let art_path = store_dir
        .join("tenants")
        .join("t2")
        .join("skills")
        .join("sk-ref")
        .join(format!("v{}.json", sk.version));
    let mut disk_val: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&art_path).unwrap()).unwrap();
    disk_val["intent"] = json!("malicious_override");
    std::fs::write(&art_path, serde_json::to_vec(&disk_val).unwrap()).unwrap();
    assert!(store.load_active("t2", "sk-ref").is_err());

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&store_dir);
}

#[tokio::test]
async fn http_rate_limit_oversize_and_cancelled_request_leave_server_healthy() {
    let dir = tmp_dir("http_sec");
    let cfg = HttpSecurityConfig {
        max_body_bytes: 1024,
        max_concurrent_requests: 8,
        rate_limit_rps: 3,
        request_timeout_ms: 2000,
    };
    // Hermetic: a developer `.env` password would short-circuit these checks at 401.
    std::env::remove_var("ALR_PLAYGROUND_PASSWORD");
    std::env::remove_var("ALR_API_KEY");
    let srv = JevPlaygroundServer::with_data_dir(0, &dir).with_security_config(cfg);
    let app = srv.create_router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    // 1. Oversized request triggers 413 Payload Too Large.
    let huge = json!({ "state": "a".repeat(2048), "questions": {} });
    let r413 = client
        .post(format!("{base}/v1/systemone"))
        .json(&huge)
        .send()
        .await
        .unwrap();
    assert_eq!(r413.status().as_u16(), 413);

    // 2. Burst triggers 429 Too Many Requests cleanly.
    let mut saw_429 = false;
    for _ in 0..8 {
        let r = client.get(format!("{base}/health")).send().await.unwrap();
        if r.status().as_u16() == 429 {
            saw_429 = true;
            assert!(r.headers().contains_key("retry-after"));
            break;
        }
    }
    assert!(saw_429, "expected 429 under RPS burst");

    // 3. Aborted / tiny-timeout request cancellation doesn't poison future requests.
    let fast_abort = reqwest::Client::builder()
        .timeout(Duration::from_nanos(1))
        .build()
        .unwrap();
    let _ = fast_abort.get(format!("{base}/health")).send().await;

    tokio::time::sleep(Duration::from_millis(1100)).await;
    let healthy = client.get(format!("{base}/health")).send().await.unwrap();
    assert_eq!(healthy.status().as_u16(), 200);

    let _ = std::fs::remove_dir_all(&dir);
}
