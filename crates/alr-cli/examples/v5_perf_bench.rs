//! V5 Performance Benchmark Suite (§21).
//!
//! Measures end-to-end training time, single-query p50/p95/p99 latency, batch throughput,
//! compiled multi-skill evaluation, and E5 / NLI ONNX CPU latencies.
//! Outputs `data/audit/v5/v5-perf-bench.json`.

use alr_models::classifiers::{
    DenseLinearClassifier, LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier,
};
use alr_models::compiled_store::{hash_examples_hex, CompiledSkillStore, MultiSkillExecutor};
use alr_models::decision_runtime::{CalibrationRuntime, RiskClass};
use alr_models::external_datasets::{DatasetStore, IntentExample};
use alr_models::learner::{LabeledExample, PrototypeLearner};
use alr_semantic::{E5OnnxEncoder, EntailmentBackend, ModelStore, NliOnnxBackend, SemanticEncoder};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Instant;

fn percentile(sorted: &[u128], p: usize) -> u128 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() - 1) * p) / 100;
    sorted[idx]
}

fn latency_stats(samples: &mut [u128]) -> Value {
    samples.sort_unstable();
    let total_us: u128 = samples.iter().sum();
    let qps = if total_us == 0 {
        0.0
    } else {
        (samples.len() as f64) / (total_us as f64 / 1_000_000.0)
    };
    json!({
        "n": samples.len(),
        "p50_us": percentile(samples, 50),
        "p95_us": percentile(samples, 95),
        "p99_us": percentile(samples, 99),
        "mean_us": total_us as f64 / samples.len().max(1) as f64,
        "qps": qps,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== V5 Performance Benchmark Suite (§21) ===");
    let ds_store = DatasetStore::from_env();
    let b77 = ds_store.load_dev_intent_bundle("banking77")?;
    let val_texts: Vec<&str> = b77.validation.iter().map(|e| e.text.as_str()).collect();
    let tr_in: Vec<&IntentExample> = b77.train.iter().filter(|e| !e.is_oos).collect();
    let tr_texts: Vec<&str> = tr_in.iter().map(|e| e.text.as_str()).collect();
    let tr_labels: Vec<&str> = tr_in.iter().map(|e| e.label.as_str()).collect();

    // 1. PrototypeLearner fit + inference
    let proto_ex: Vec<LabeledExample> = tr_in
        .iter()
        .map(|e| LabeledExample::new(&e.text, &e.label))
        .collect();
    let t_pfit = Instant::now();
    let mut proto = PrototypeLearner::new().with_min_similarity(0.0);
    proto.fit_fresh(&proto_ex);
    let proto_fit_ms = t_pfit.elapsed().as_secs_f64() * 1000.0;
    let mut proto_lats = Vec::with_capacity(val_texts.len());
    for q in &val_texts {
        let t0 = Instant::now();
        let _ = proto.predict(q);
        proto_lats.push(t0.elapsed().as_micros());
    }
    let proto_stats = latency_stats(&mut proto_lats);

    // 2. SparseLinearClassifier fit + inference (zero E5 calls)
    let t_sfit = Instant::now();
    let sparse = SparseLinearClassifier::fit(
        &tr_texts,
        &tr_labels,
        SparseFeatureConfig::hybrid_sparse_masked(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 40,
            learning_rate: 0.10,
            batch_size: 128,
            seed: 11,
        },
    );
    let sparse_fit_ms = t_sfit.elapsed().as_secs_f64() * 1000.0;
    let mut sparse_lats = Vec::with_capacity(val_texts.len());
    for q in &val_texts {
        let t0 = Instant::now();
        let _ = sparse.predict(q);
        sparse_lats.push(t0.elapsed().as_micros());
    }
    let sparse_stats = latency_stats(&mut sparse_lats);

    // 3. CompiledSkillStore persistent load + MultiSkillExecutor::evaluate_loaded (7-intent specialist student)
    let targets = [
        "Refund_not_showing_up",
        "cancel_transfer",
        "card_payment_not_recognised",
        "pending_transfer",
        "extra_charge_on_statement",
        "declined_card_payment",
        "transaction_charged_twice",
    ];
    let sub7: Vec<&IntentExample> = tr_in
        .iter()
        .copied()
        .filter(|e| targets.contains(&e.label.as_str()))
        .collect();
    let sub7_texts: Vec<&str> = sub7.iter().map(|e| e.text.as_str()).collect();
    let sub7_labels: Vec<&str> = sub7.iter().map(|e| e.label.as_str()).collect();
    let student7 = SparseLinearClassifier::fit(
        &sub7_texts,
        &sub7_labels,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 40,
            learning_rate: 0.12,
            batch_size: 64,
            seed: 11,
        },
    );
    let skill_dir = std::env::temp_dir().join(format!("alr-perf-skills-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&skill_dir);
    let store = CompiledSkillStore::new(&skill_dir);
    let tr_hash = hash_examples_hex(&proto_ex);
    for intent in targets {
        let pos: Vec<&str> = b77
            .calibration
            .iter()
            .filter(|e| e.label == intent)
            .map(|e| e.text.as_str())
            .collect();
        let neg: Vec<&str> = b77
            .calibration
            .iter()
            .filter(|e| e.label != intent)
            .take(pos.len() * 2)
            .map(|e| e.text.as_str())
            .collect();
        let sk = store.compile_sparse_student(
            "bench",
            &format!("sk-{intent}"),
            "banking",
            intent,
            student7.clone(),
            &pos,
            &neg,
            0.50,
            0.30,
            RiskClass::Financial,
            &tr_hash,
            &b77.split_sha256,
            "sparse-word-char-v1",
            &["classify_intent"],
            vec!["classify_intent".into()],
        )?;
        store.activate("bench", &sk.skill_id, sk.version)?;
    }
    let t_reload = Instant::now();
    let loaded =
        CompiledSkillStore::new(&skill_dir).list_active_skills("bench", Some("banking"))?;
    let reload_ms = t_reload.elapsed().as_secs_f64() * 1000.0;
    let cal_rt = CalibrationRuntime::load(Path::new("models/calibration"), "alr-semantic-v4").ok();
    let mut ms_lats = Vec::with_capacity(val_texts.len());
    for q in &val_texts {
        let t0 = Instant::now();
        let _ = MultiSkillExecutor::evaluate_loaded(
            &loaded,
            "banking",
            q,
            0.10,
            cal_rt.as_ref(),
            RiskClass::Financial,
        );
        ms_lats.push(t0.elapsed().as_micros());
    }
    let ms_stats = latency_stats(&mut ms_lats);
    let _ = std::fs::remove_dir_all(&skill_dir);

    // 4. DenseLinearClassifier head latency
    let dummy_embs: Vec<Vec<f32>> = (0..385)
        .map(|i| {
            let mut v = vec![0.0f32; 384];
            v[i % 384] = 1.0;
            v
        })
        .collect();
    let dummy_lbls: Vec<&str> = (0..385).map(|i| tr_labels[i % tr_labels.len()]).collect();
    let dense = DenseLinearClassifier::fit(
        &dummy_embs,
        &dummy_lbls,
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 20,
            learning_rate: 0.05,
            batch_size: 64,
            seed: 11,
        },
    );
    let qv = vec![0.05f32; 384];
    let mut dense_lats = Vec::with_capacity(1000);
    for _ in 0..1000 {
        let t0 = Instant::now();
        let _ = dense.predict(&qv);
        dense_lats.push(t0.elapsed().as_micros());
    }
    let dense_stats = latency_stats(&mut dense_lats);

    // 5. Optional ONNX CPU E5 + MiniLMv2 benchmarks (64 validation strings / pairs)
    let model_store = ModelStore::from_env();
    let mut onnx_bench = serde_json::Map::new();
    if let Ok(e5) = E5OnnxEncoder::load(&model_store, "e5-small", 4) {
        let sample_q: Vec<String> = val_texts
            .iter()
            .take(64)
            .map(|s| (*s).to_string())
            .collect();
        let mut single_lats = Vec::with_capacity(sample_q.len());
        for s in &sample_q {
            let t0 = Instant::now();
            let _ = e5.encode_query(s)?;
            single_lats.push(t0.elapsed().as_micros());
        }
        let t_b = Instant::now();
        let _ = e5.encode_batch(&sample_q)?;
        let batch_ms = t_b.elapsed().as_secs_f64() * 1000.0;
        onnx_bench.insert(
            "e5_small_cpu".into(),
            json!({
                "single_query": latency_stats(&mut single_lats),
                "batch64_total_ms": batch_ms,
                "batch64_ms_per_text": batch_ms / sample_q.len() as f64,
            }),
        );
    }
    if let Ok(nli) = NliOnnxBackend::load(&model_store, "minilmv2-l6-mnli", 4) {
        let pairs: Vec<(String, String)> = val_texts
            .iter()
            .take(64)
            .map(|s| {
                (
                    (*s).to_string(),
                    "customer asks about card payment issue".to_string(),
                )
            })
            .collect();
        let mut nli_lats = Vec::with_capacity(pairs.len());
        for (p, h) in &pairs {
            let t0 = Instant::now();
            let _ = nli.infer(p, h)?;
            nli_lats.push(t0.elapsed().as_micros());
        }
        let t_nb = Instant::now();
        let _ = nli.infer_batch(&pairs)?;
        let batch_ms = t_nb.elapsed().as_secs_f64() * 1000.0;
        onnx_bench.insert(
            "minilmv2_l6_mnli_cpu".into(),
            json!({
                "single_pair": latency_stats(&mut nli_lats),
                "batch64_total_ms": batch_ms,
                "batch64_ms_per_pair": batch_ms / pairs.len() as f64,
            }),
        );
    }

    println!(
        "  Prototype fit={proto_fit_ms:.1}ms p50={}µs | SparseStudent fit={sparse_fit_ms:.1}ms p50={}µs | MultiSkill(7) reload={reload_ms:.1}ms p50={}µs | DenseHead p50={}µs",
        proto_stats["p50_us"], sparse_stats["p50_us"], ms_stats["p50_us"], dense_stats["p50_us"]
    );

    let report = json!({
        "experiment": "v5_performance_benchmarks",
        "banking77_val_queries": val_texts.len(),
        "prototype_learner": {
            "fit_ms": proto_fit_ms,
            "inference": proto_stats,
        },
        "sparse_student": {
            "fit_ms": sparse_fit_ms,
            "weight_bytes": sparse.weight_bytes(),
            "inference": sparse_stats,
        },
        "compiled_multiskill_7_with_calibration": {
            "disk_reload_verify_ms": reload_ms,
            "inference": ms_stats,
        },
        "dense_linear_head_384d": {
            "inference": dense_stats,
        },
        "onnx_cpu_benchmarks": onnx_bench,
    });
    let out = Path::new("data/audit/v5/v5-perf-bench.json");
    if let Some(p) = out.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(out, serde_json::to_string_pretty(&report)?)?;
    println!("wrote {}", out.display());
    Ok(())
}
