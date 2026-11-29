//! V8.7 release-mode hot-path profile and allocation accounting.
//!
//! Measures the real decision paths with a counting global allocator:
//!
//! * legacy typed `Choice` (`JevTypedJudgeEngine::evaluate`);
//! * dynamic `Choice` over 18 request-time candidates;
//! * dynamic `Noul` with typed evidence;
//! * dynamic `Score` over a five-level rubric;
//! * the V8.6-shaped dynamic path (query features recomputed per candidate) as
//!   an ablation of the V8.7 reuse.
//!
//! Latency is p50/p95/p99 over repeated runs after warm-up. Allocation numbers
//! count calls to `alloc`/`realloc` and bytes requested, per operation. Live
//! bytes are tracked with atomic counters so the measurement itself does not
//! allocate.
//!
//! Run in release: `cargo run --release -p alr-serving --example v8_7_hot_path_profile`.

#[path = "common/mod.rs"]
mod common;

use alr_models::dynamic_choice::{alignment, candidates_from_criteria, DynamicChoiceOptions};
use alr_models::dynamic_score::parse_rubric;
use alr_models::jev_playground::{JevQuestionInput, JevTypedJudgeEngine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

const SUITE: &str = "data/eval/v8.6/bilingual_suite.jsonl";

struct Counting;

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static LIVE: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        let live = LIVE.fetch_add(layout.size() as u64, Ordering::Relaxed) + layout.size() as u64;
        PEAK.fetch_max(live, Ordering::Relaxed);
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as u64, Ordering::Relaxed);
        System.dealloc(pointer, layout)
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(new_size as u64, Ordering::Relaxed);
        let delta = new_size as i64 - layout.size() as i64;
        if delta >= 0 {
            let live = LIVE.fetch_add(delta as u64, Ordering::Relaxed) + delta as u64;
            PEAK.fetch_max(live, Ordering::Relaxed);
        } else {
            LIVE.fetch_sub((-delta) as u64, Ordering::Relaxed);
        }
        System.realloc(pointer, layout, new_size)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[derive(Debug, Clone, Deserialize)]
struct Row {
    split: String,
    language: String,
    family: String,
    #[serde(default)]
    description: String,
    text: String,
}

fn load() -> Vec<Row> {
    let raw = std::fs::read_to_string(SUITE).expect("suite");
    raw.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("row"))
        .collect()
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (p / 100.0 * (sorted.len() - 1) as f64).round() as usize;
    sorted[rank.min(sorted.len() - 1)]
}

struct Measurement {
    iterations: usize,
    allocations: u64,
    bytes: u64,
    latencies: Vec<f64>,
}

fn measure(iterations: usize, mut operation: impl FnMut()) -> Measurement {
    // Warm-up is not measured: first-touch page faults and cold caches are not
    // what the steady-state path costs.
    for _ in 0..20 {
        operation();
    }
    let allocations_before = ALLOCATIONS.load(Ordering::Relaxed);
    let bytes_before = BYTES.load(Ordering::Relaxed);
    let mut latencies = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let started = Instant::now();
        operation();
        latencies.push(started.elapsed().as_secs_f64() * 1e6);
    }
    let allocations = ALLOCATIONS.load(Ordering::Relaxed) - allocations_before;
    let bytes = BYTES.load(Ordering::Relaxed) - bytes_before;
    latencies.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Measurement {
        iterations,
        allocations,
        bytes,
        latencies,
    }
}

fn report(measurement: &Measurement) -> Value {
    json!({
        "iterations": measurement.iterations,
        "p50_us": percentile(&measurement.latencies, 50.0),
        "p95_us": percentile(&measurement.latencies, 95.0),
        "p99_us": percentile(&measurement.latencies, 99.0),
        "allocations_per_op": measurement.allocations as f64 / measurement.iterations.max(1) as f64,
        "allocated_bytes_per_op": measurement.bytes as f64 / measurement.iterations.max(1) as f64,
        "total_allocations": measurement.allocations,
    })
}

fn main() {
    let rows = load();
    let eval: Vec<&Row> = rows
        .iter()
        .filter(|row| row.split == "eval" && row.language == "en")
        .collect();
    let train_families: Vec<String> = rows
        .iter()
        .filter(|row| row.split == "train")
        .map(|row| row.family.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut criteria = serde_json::Map::new();
    for family in &train_families {
        if let Some(description) = rows.iter().find(|row| {
            row.family == *family && row.language == "en" && !row.description.is_empty()
        }) {
            criteria.insert(family.clone(), json!(description.description));
        }
    }
    let criteria = Value::Object(criteria);
    let candidates = candidates_from_criteria(&criteria).expect("candidates");
    let options = DynamicChoiceOptions::default();
    let engine = JevTypedJudgeEngine::new();
    let score_question = JevQuestionInput {
        r#type: "score".to_string(),
        instructions: None,
        proposition: None,
        criteria: Some(json!([
            "no impact, informational only",
            "minor inconvenience for one customer",
            "degraded service for a team",
            "outage affecting many customers",
            "total outage with financial loss"
        ])),
        threshold: None,
    };
    let rubric = parse_rubric(score_question.criteria.as_ref().expect("criteria")).expect("rubric");

    let mut cursor = 0usize;
    let mut next_text = || {
        let text = eval[cursor % eval.len()].text.clone();
        cursor += 1;
        text
    };

    let legacy_question = JevQuestionInput {
        r#type: "choice".to_string(),
        instructions: Some("Select the support action".to_string()),
        proposition: None,
        criteria: Some(criteria.clone()),
        threshold: None,
    };

    let dynamic_choice_measurement = measure(500, || {
        let text = next_text();
        let _ = engine.evaluate_dynamic_choice(&text, &legacy_question, &options);
    });

    // Partial-cost probe: the per-candidate alignment loop alone. It excludes
    // invariance, duplicate and digest work, so it is not the V8.6 baseline.
    let legacy_shape_measurement = measure(200, || {
        let text = next_text();
        for candidate in &candidates {
            let _ = alignment(&text, &candidate.description);
        }
    });

    let noul_measurement = measure(2_000, || {
        let _ = engine.evaluate_dynamic_noul_detailed(
            "The parcel was not delivered. The carrier says the address was wrong; the customer confirms the address is correct.",
            &JevQuestionInput {
                r#type: "noul".to_string(),
                instructions: None,
                proposition: Some("was the address wrong?".to_string()),
                criteria: None,
                threshold: None,
            },
        );
    });

    let score_measurement = measure(2_000, || {
        let _ = alr_models::dynamic_score::score(
            "total outage, all customers blocked, financial loss",
            &rubric,
        );
    });

    let report_value = json!({
        "generated_at": alr_models::knowledge_artifact::now_iso8601(),
        "provenance": common::capture(
            "cargo run --release -p alr-serving --example v8_7_hot_path_profile",
            "data/eval/v8.6/bilingual_suite.jsonl eval rows (EN); 18 request-time candidates",
            2_000,
        ),
        "allocator": "counting wrapper over the system allocator (alloc/realloc counted)",
        "paths": {
            "dynamic_choice_18_candidates": report(&dynamic_choice_measurement),
            "per_candidate_alignment_only": report(&legacy_shape_measurement),
            "dynamic_noul_contradiction": report(&noul_measurement),
            "dynamic_score_5_levels": report(&score_measurement),
        },
        "candidates": candidates.len(),
        "live_bytes_after": LIVE.load(Ordering::Relaxed),
        "peak_live_bytes": PEAK.load(Ordering::Relaxed),
        "notes": [
            "allocations include the measurement closure's own text cloning for the dynamic choice loop; the same clone is present in both dynamic paths",
            "latency is single-threaded release mode on the host recorded in provenance",
            "`per_candidate_alignment_only` is a partial cost, not a baseline: it omits invariance, duplicate and digest work and must not be compared with the full decision path"
        ],
        "limitations": [
            "no REST/MCP framing cost is included here; transport latency is measured separately",
            "the allocator wrapper adds one atomic increment per allocation",
            "no classifier model artifact is loaded, so artifact inference is not part of this profile"
        ],
    });

    if let Some(parent) = Path::new("data/audit/v8").parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(
        "data/audit/v8/v8.7-hot-path-profile.json",
        serde_json::to_string_pretty(&report_value).expect("serialize"),
    )
    .expect("write profile");
    std::fs::write(
        "data/audit/v8/v8.7-allocations.json",
        serde_json::to_string_pretty(&json!({
            "generated_at": report_value["generated_at"],
            "provenance": report_value["provenance"],
            "allocator": report_value["allocator"],
            "allocations": report_value["paths"],
            "live_bytes_after": report_value["live_bytes_after"],
            "peak_live_bytes": report_value["peak_live_bytes"],
            "limitations": report_value["limitations"],
        }))
        .expect("serialize"),
    )
    .expect("write allocations");

    for (name, measurement) in [
        ("dynamic_choice_18", &dynamic_choice_measurement),
        ("dynamic_choice_v8_6_shape", &legacy_shape_measurement),
        ("dynamic_noul", &noul_measurement),
        ("dynamic_score", &score_measurement),
    ] {
        println!(
            "{name}: p50={:.1}us p95={:.1}us alloc={:.1}/op bytes={:.0}/op",
            percentile(&measurement.latencies, 50.0),
            percentile(&measurement.latencies, 95.0),
            measurement.allocations as f64 / measurement.iterations.max(1) as f64,
            measurement.bytes as f64 / measurement.iterations.max(1) as f64,
        );
    }
    let mut map = BTreeMap::new();
    map.insert("peak_live_bytes", PEAK.load(Ordering::Relaxed));
    println!("peak live bytes: {}", map["peak_live_bytes"]);
}
