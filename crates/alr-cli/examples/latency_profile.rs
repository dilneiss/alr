//! Per-primitive latency profile of the typed engine.
//!
//! Measures cold start (first call after construction) and warm p50/p95/p99 per
//! primitive. It reports measured numbers only: no competitor comparison and no
//! universal inference-speed claim.
//!
//! Usage:
//!   cargo run --release -p alr-cli --example latency_profile -- --json

use alr_cli::kit_split::{load_catalog_bytes, Split};
use alr_models::jev_playground::{JevDecisionRequest, JevTypedJudgeEngine};
use serde_json::json;
use std::collections::BTreeMap;
use std::time::Instant;

fn percentile(sorted: &[u128], p: f64) -> u128 {
    if sorted.is_empty() {
        return 0;
    }
    let index = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

fn main() {
    let json_mode = std::env::args().any(|a| a == "--json");
    let (_, catalog) = load_catalog_bytes().expect("catalog");
    let engine = JevTypedJudgeEngine::new();

    let mut requests: Vec<&JevDecisionRequest> = Vec::new();
    for app in catalog.apps.iter().filter(|a| a.modelo) {
        for case in &app.casos {
            requests.push(&case.request);
        }
    }

    // Cold start: first evaluation on a fresh engine.
    let cold_engine = JevTypedJudgeEngine::new();
    let cold_start = Instant::now();
    let _ = cold_engine.evaluate(requests[0]);
    let cold_micros = cold_start.elapsed().as_micros();

    // Warm, per primitive: measure each question type in isolation.
    let mut per_primitive: BTreeMap<String, Vec<u128>> = BTreeMap::new();
    let mut per_request: Vec<u128> = Vec::new();

    for _ in 0..20 {
        for request in &requests {
            let start = Instant::now();
            let _ = engine.evaluate(request);
            per_request.push(start.elapsed().as_micros());

            for (id, question) in &request.questions {
                let single = JevDecisionRequest {
                    model: request.model.clone(),
                    state: request.state.clone(),
                    questions: [(id.clone(), question.clone())].into_iter().collect(),
                };
                let start = Instant::now();
                let _ = engine.evaluate(&single);
                per_primitive
                    .entry(question.r#type.clone())
                    .or_default()
                    .push(start.elapsed().as_micros());
            }
        }
    }

    let mut summary = serde_json::Map::new();
    for (primitive, mut samples) in per_primitive {
        samples.sort_unstable();
        let mean = samples.iter().sum::<u128>() as f64 / samples.len() as f64;
        summary.insert(
            primitive,
            json!({
                "samples": samples.len(),
                "p50_micros": percentile(&samples, 0.50),
                "p95_micros": percentile(&samples, 0.95),
                "p99_micros": percentile(&samples, 0.99),
                "mean_micros": mean,
            }),
        );
    }
    per_request.sort_unstable();
    let request_summary = json!({
        "samples": per_request.len(),
        "p50_micros": percentile(&per_request, 0.50),
        "p95_micros": percentile(&per_request, 0.95),
        "p99_micros": percentile(&per_request, 0.99),
        "mean_micros": per_request.iter().sum::<u128>() as f64 / per_request.len() as f64,
    });

    let report = json!({
        "engine": "JevTypedJudgeEngine::new",
        "profile": "release",
        "cold_start_micros": cold_micros,
        "per_request": request_summary,
        "per_primitive": summary,
        "split_measured": Split::All.as_str(),
        "requests": requests.len(),
        "iterations": 20,
    });

    if json_mode {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    } else {
        println!(
            "cold start: {} µs · {} requests × 20 iterations",
            cold_micros,
            requests.len()
        );
        println!("per request: {:?}", request_summary);
        for (primitive, values) in report["per_primitive"].as_object().unwrap() {
            println!("  {primitive}: {values}");
        }
    }
}
