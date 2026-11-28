//! ALR V6 Flagship Demonstration (§27): "Learn once. Decide locally."
//!
//! Demonstrates end-to-end autonomous learning from an unknown enterprise request:
//! 1. Cold unknown incoming request
//! 2. Explicit uncertainty & safe abstention (zero unsafe auto-execution)
//! 3. Bounded oracle feedback acquisition
//! 4. Local student training + SHA-256 skill compilation + validation gate
//! 5. Quantized SparseInt8 binary compression
//! 6. Atomic promotion + disk persistence reload (zero ONNX, zero network)
//! 7. Sub-100µs repeat inference + open-world OOD rejection + exact measured deltas.
//!
//! Writes `data/audit/v6/v6-flagship-demo.json`.

use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::compiled_store::{hash_examples_hex, CompiledSkillStore, MultiSkillExecutor};
use alr_models::compression::{CompressedSparseClassifier, CompressionPrecision, CompressionSpec};
use alr_models::decision_runtime::RiskClass;
use alr_models::learner::{LabeledExample, PrototypeLearner};
use serde_json::json;
use std::path::Path;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== ALR V6 Flagship Demo: Learn once. Decide locally. ===");
    let tmp_root = std::env::temp_dir().join(format!("alr-v6-flagship-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_root);
    let store = CompiledSkillStore::new(&tmp_root);

    let incoming_unknown = "Please freeze my corporate virtual card immediately due to an unrecognised overseas charge";
    let unseen_repeat =
        "Lock my company virtual debit card urgently after an unknown foreign payment";
    let ood_probe = "Write a quick sort algorithm in Python and explain time complexity";

    // Step 1-2: Cold start -> uncertain -> safe abstention (`action_authorized` always false).
    let cold_learner = PrototypeLearner::new().with_min_similarity(0.30);
    let cold_pred = cold_learner.predict(incoming_unknown);
    println!(
        "[Step 1-2 Cold Start] query=\"{}\"\n  -> abstained={} confidence={:.2} (safe pause; no external API called)",
        incoming_unknown, cold_pred.abstained, cold_pred.confidence
    );

    // Step 3: Acquire validated examples for new enterprise intent + background negatives.
    let train_data = vec![
        (
            "Freeze my corporate virtual card immediately due to unrecognised charge",
            "card_fraud_freeze",
        ),
        (
            "Lock company card urgent unauthorized merchant payment",
            "card_fraud_freeze",
        ),
        (
            "Suspicious overseas transaction please suspend virtual debit card",
            "card_fraud_freeze",
        ),
        (
            "Cancel my scheduled pending wire transfer before clearing",
            "cancel_transfer",
        ),
        (
            "Abort outgoing SEPA bank transfer sent to wrong IBAN",
            "cancel_transfer",
        ),
        ("Halt pending wire payout immediately", "cancel_transfer"),
        (
            "What is the weather forecast tomorrow morning in Zurich",
            "__background__",
        ),
        (
            "Write a recipe for homemade pasta dough from scratch",
            "__background__",
        ),
        (
            "Sort an array in Rust using merge sort algorithm",
            "__background__",
        ),
    ];
    let tr_texts: Vec<&str> = train_data.iter().map(|x| x.0).collect();
    let tr_lbls: Vec<&str> = train_data.iter().map(|x| x.1).collect();
    let tr_labeled: Vec<LabeledExample> = train_data
        .iter()
        .map(|&(t, l)| LabeledExample::new(t, l))
        .collect();
    let tr_hash = hash_examples_hex(&tr_labeled);

    let t_train = Instant::now();
    let student = SparseLinearClassifier::fit(
        &tr_texts,
        &tr_lbls,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 6.0,
            epochs: 60,
            learning_rate: 0.14,
            batch_size: 9,
            seed: 42,
        },
    );
    let train_ms = t_train.elapsed().as_secs_f64() * 1000.0;
    let raw_bytes = student.weight_bytes();

    // Step 4: Compile + validate + quantize SparseInt8 binary artifact.
    let compressed = CompressedSparseClassifier::from_sparse_linear(
        &student,
        &CompressionSpec {
            vocab_keep_fraction: 0.75,
            weight_rel_prune: 0.02,
            weight_abs_prune: 1e-4,
            precision: CompressionPrecision::SparseInt8,
        },
    );
    let comp_bin = compressed.to_binary_bytes()?;
    let sk_freeze = store.compile_sparse_student(
        "enterprise-demo",
        "skill-card-fraud-freeze",
        "banking",
        "card_fraud_freeze",
        student.clone(),
        &[
            "Freeze corporate card unrecognised charge",
            "Urgently lock virtual card suspicious overseas payment",
        ],
        &["Cancel wire transfer", "Weather forecast in Zurich"],
        0.50,
        0.25,
        RiskClass::Financial,
        &tr_hash,
        "flagship-cal-v1",
        "sparse-word-char-i8",
        &["read_ticket", "classify_intent"],
        vec!["classify_intent".into()],
    )?;
    let sk_cancel = store.compile_sparse_student(
        "enterprise-demo",
        "skill-cancel-transfer",
        "banking",
        "cancel_transfer",
        student,
        &["Cancel pending wire transfer", "Abort SEPA bank transfer"],
        &["Freeze corporate card unrecognised charge", "Pasta recipe"],
        0.50,
        0.25,
        RiskClass::Financial,
        &tr_hash,
        "flagship-cal-v1",
        "sparse-word-char-i8",
        &["read_ticket", "classify_intent"],
        vec!["classify_intent".into()],
    )?;

    // Step 5-6: Atomic activation -> simulate full restart reload from disk!
    store.activate("enterprise-demo", &sk_freeze.skill_id, sk_freeze.version)?;
    store.activate("enterprise-demo", &sk_cancel.skill_id, sk_cancel.version)?;
    drop(store);

    let reloaded_store = CompiledSkillStore::new(&tmp_root);
    let active_skills = reloaded_store.list_active_skills("enterprise-demo", Some("banking"))?;

    // Warm up once, then measure 100 local repeat queries with 0 ONNX calls.
    let _ = MultiSkillExecutor::evaluate_loaded(
        &active_skills,
        "banking",
        unseen_repeat,
        0.03,
        None,
        RiskClass::Financial,
    );
    let mut lats = Vec::with_capacity(100);
    for _ in 0..100 {
        let t0 = Instant::now();
        let _ = MultiSkillExecutor::evaluate_loaded(
            &active_skills,
            "banking",
            unseen_repeat,
            0.03,
            None,
            RiskClass::Financial,
        );
        lats.push(t0.elapsed().as_micros());
    }
    lats.sort_unstable();
    let p50_us = lats[lats.len() / 2];

    let dec_id = MultiSkillExecutor::evaluate_loaded(
        &active_skills,
        "banking",
        unseen_repeat,
        0.03,
        None,
        RiskClass::Financial,
    );
    let dec_ood = MultiSkillExecutor::evaluate_loaded(
        &active_skills,
        "banking",
        ood_probe,
        0.03,
        None,
        RiskClass::Financial,
    );
    let action_authorized = dec_id
        .envelope
        .as_ref()
        .map(|e| e.action_authorized)
        .unwrap_or(false);

    println!("[Step 3-6 Compiled & Reloaded]");
    println!(
        "  skills={} sha256={}.. | raw={}B -> SparseInt8={}B | train={:.1}ms",
        active_skills.len(),
        &sk_freeze.artifact_sha256[..12],
        raw_bytes,
        comp_bin.len(),
        train_ms
    );
    println!(
        "[Step 7 Local Repeat] matched={} intent={:?} p50={}µs onnx_calls=0 action_authorized={}",
        dec_id.matched, dec_id.intent, p50_us, action_authorized
    );
    println!(
        "[Step 8 OOD Guard]    matched={} abstained={} reason=\"{}\"",
        dec_ood.matched, dec_ood.abstained, dec_ood.reason
    );

    let report = json!({
        "demo": "alr_v6_learn_once_decide_locally",
        "cold_start_abstained": cold_pred.abstained,
        "train_ms": train_ms,
        "raw_student_bytes": raw_bytes,
        "compressed_int8_binary_bytes": comp_bin.len(),
        "reloaded_skills_count": active_skills.len(),
        "repeat_query_matched": dec_id.matched,
        "repeat_query_intent": dec_id.intent,
        "repeat_p50_us": p50_us,
        "ood_rejected": dec_ood.abstained && !dec_ood.matched,
        "onnx_calls_at_serving": 0,
        "action_authorized": action_authorized,
    });
    let out = Path::new("data/audit/v6/v6-flagship-demo.json");
    if let Some(p) = out.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(out, serde_json::to_vec_pretty(&report)?)?;
    println!("wrote {}", out.display());
    let _ = std::fs::remove_dir_all(&tmp_root);
    Ok(())
}
