//! V8.4 semantic profile: component latency, input-length matrix, concurrency,
//! session-pool comparison and resident memory.
//!
//! ```text
//! cargo run -p alr-semantic --release --example v8_4_profile -- \
//!   --out data/audit/v8/v8.4-semantic-profile.json
//! ```
//!
//! The example times real ONNX Runtime sessions against the locally installed,
//! manifest-verified `e5-small` model. It does not download anything.

use alr_semantic::encoder::EncoderOptions;
use alr_semantic::entailment::{EntailmentBackend, NliOnnxBackend};
use alr_semantic::{E5OnnxEncoder, ModelStore};
use serde_json::{json, Value};
use std::time::Instant;

const LENGTHS: [usize; 7] = [8, 16, 32, 64, 128, 256, 512];
const CONCURRENCY: [usize; 6] = [1, 2, 4, 8, 16, 32];
const WORDS: [&str; 12] = [
    "refund",
    "payment",
    "card",
    "customer",
    "please",
    "help",
    "duplicate",
    "charge",
    "status",
    "transfer",
    "reembolso",
    "cobranca",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let out = arg_value(&args, "--out")
        .unwrap_or_else(|| "data/audit/v8/v8.4-semantic-profile.json".to_string());
    let sessions = arg_usize(&args, "--sessions").unwrap_or(2);
    let threads = arg_usize(&args, "--threads").unwrap_or(2);
    let repeats = arg_usize(&args, "--repeats").unwrap_or(20);
    let hold_seconds = arg_usize(&args, "--hold-seconds").unwrap_or(0);
    let with_nli = args.iter().any(|a| a == "--nli");
    let compare_sessions = args.iter().any(|a| a == "--compare-sessions");

    let store = ModelStore::from_env();
    let manifest = store.manifest("e5-small")?;
    let model_bytes = manifest
        .files
        .iter()
        .find(|f| f.path == "model.onnx")
        .map(|f| f.bytes)
        .unwrap_or(0);
    let tokenizer_bytes = manifest
        .files
        .iter()
        .find(|f| f.path == "tokenizer.json")
        .map(|f| f.bytes)
        .unwrap_or(0);
    let model_sha = manifest
        .files
        .iter()
        .find(|f| f.path == "model.onnx")
        .map(|f| f.sha256.clone())
        .unwrap_or_default();

    let baseline_rss = memory::rss();
    let load_started = Instant::now();
    let encoder = E5OnnxEncoder::load_with_options(
        &store,
        "e5-small",
        EncoderOptions::new(threads, sessions, 512),
    )?;
    let load_ms = load_started.elapsed().as_secs_f64() * 1000.0;
    let loaded_rss = memory::rss();

    let first_started = Instant::now();
    let (_vector, first_stages) =
        encoder.encode_passage_timed("query about a duplicate payment")?;
    let first_inference_ms = first_started.elapsed().as_secs_f64() * 1000.0;
    let first_inference_rss = memory::rss();

    let mut length_rows = Vec::new();
    for target in LENGTHS {
        let text = build_text(target);
        // One warm-up, then measured repeats.
        let _ = encoder.encode_passage_timed(&text)?;
        let mut totals = Vec::with_capacity(repeats);
        let mut stages = Vec::with_capacity(repeats);
        let mut measured_tokens = 0usize;
        for _ in 0..repeats {
            let (_, timing) = encoder.encode_passage_timed(&text)?;
            measured_tokens = timing.tokens;
            totals.push(timing.total_us);
            stages.push(timing);
        }
        length_rows.push(json!({
            "target_words": target,
            "measured_tokens": measured_tokens,
            "samples": repeats,
            "p50_us": percentile(&mut totals, 0.50),
            "p95_us": percentile(&mut totals, 0.95),
            "p99_us": percentile(&mut totals, 0.99),
            "mean_us": mean(&totals),
            "stages_median_us": {
                "tokenize": median_stage(&stages, |s| s.tokenize_us),
                "tensors": median_stage(&stages, |s| s.tensor_us),
                "inference": median_stage(&stages, |s| s.inference_us),
                "pooling": median_stage(&stages, |s| s.pooling_us),
            },
            "truncated_inputs": encoder.truncated_inputs(),
        }));
    }

    let mut concurrency_rows = Vec::new();
    for clients in CONCURRENCY {
        concurrency_rows.push(bench_concurrency(&encoder, clients, repeats));
    }

    let row_at_8 = concurrency_rows
        .iter()
        .find(|row| row["clients"] == 8)
        .cloned();
    let mut session_comparison = vec![json!({
        "sessions": sessions,
        "concurrency_8": row_at_8,
    })];
    let max_tokens = encoder.max_tokens();
    let truncated_total = encoder.truncated_inputs();
    if compare_sessions && sessions != 1 {
        drop(encoder);
        let single = E5OnnxEncoder::load_with_options(
            &store,
            "e5-small",
            EncoderOptions::new(threads, 1, 512),
        )?;
        let row = bench_concurrency(&single, 8, repeats);
        session_comparison.push(json!({"sessions": 1, "concurrency_8": row}));
    }

    let mut nli = Value::Null;
    if with_nli {
        let nli_started = Instant::now();
        let nli_backend = NliOnnxBackend::load(&store, "minilmv2-l6-mnli", threads)?;
        let nli_load_ms = nli_started.elapsed().as_secs_f64() * 1000.0;
        let nli_rss = memory::rss();
        let infer_started = Instant::now();
        let result = nli_backend.infer(
            "The payment was taken twice and a refund was promised.",
            "The customer was charged twice.",
        )?;
        nli = json!({
            "model": nli_backend.model_id(),
            "labels": nli_backend.labels(),
            "load_ms": nli_load_ms,
            "inference_ms": infer_started.elapsed().as_secs_f64() * 1000.0,
            "label": result.label.as_str(),
            "rss_after_load_bytes": nli_rss.map(|(w, p)| json!({"working_set": w, "peak": p})),
        });
    }

    let report = json!({
        "schema": 1,
        "round": "v8.4",
        "generated_by": "crates/alr-semantic/examples/v8_4_profile.rs",
        "command": "cargo run -p alr-semantic --release --example v8_4_profile -- --out data/audit/v8/v8.4-semantic-profile.json --compare-sessions --nli",
        "git_revision": git_revision(),
        "toolchain": rustc_version(),
        "hardware": {
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "logical_cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
        },
        "model": {
            "slug": "e5-small",
            "repo": manifest.repo,
            "revision": manifest.revision,
            "license": manifest.license,
            "model_bytes": model_bytes,
            "tokenizer_bytes": tokenizer_bytes,
            "model_sha256": model_sha,
            "sessions": sessions,
            "threads": threads,
            "max_tokens": max_tokens,
        },
        "runtime_library": runtime_library(),
        "memory": {
            "baseline": baseline_rss.map(split_rss),
            "encoder_loaded_idle": loaded_rss.map(split_rss),
            "after_first_inference": first_inference_rss.map(split_rss),
            "note": "Working set and peak working set of this process, measured with K32GetProcessMemoryInfo. Model bytes are not resident merely because the file exists.",
        },
        "cold_start_ms": load_ms,
        "first_inference_ms": first_inference_ms,
        "first_inference_stages_us": first_stages,
        "length_matrix": length_rows,
        "concurrency": concurrency_rows,
        "session_comparison": session_comparison,
        "nli": nli,
        "truncated_inputs_total": truncated_total,
        "limitations": [
            "This example links ort/tokenizers by construction; it cannot report the minimal runtime footprint.",
            "Timings are wall-clock on a shared developer host, not a controlled benchmark machine.",
            "The concurrency matrix spawns threads inside one process; a REST-level matrix is recorded separately by scripts/v8_4_semantic_profile.py."
        ],
    });

    if let Some(parent) = std::path::Path::new(&out).parent() {
        std::fs::create_dir_all(parent).ok();
    }
    std::fs::write(&out, serde_json::to_vec_pretty(&report)?)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "out": out,
            "load_ms": load_ms,
            "first_inference_ms": first_inference_ms,
            "sessions": sessions,
            "threads": threads,
            "model_bytes": model_bytes,
            "rss_loaded": loaded_rss.map(split_rss),
        }))?
    );
    if hold_seconds > 0 {
        std::thread::sleep(std::time::Duration::from_secs(hold_seconds as u64));
    }
    Ok(())
}

fn bench_concurrency(encoder: &E5OnnxEncoder, clients: usize, repeats: usize) -> Value {
    let per_client = (repeats * 4 / clients).max(4);
    let started = Instant::now();
    let mut latencies: Vec<f64> = Vec::with_capacity(clients * per_client);
    let mut errors = 0usize;
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(clients);
        for _ in 0..clients {
            handles.push(scope.spawn(|| {
                let mut local = Vec::with_capacity(per_client);
                let mut failed = 0usize;
                for index in 0..per_client {
                    let text = format!(
                        "customer asks about {} refund and {} payment",
                        WORDS[index % WORDS.len()],
                        WORDS[(index + 3) % WORDS.len()]
                    );
                    let request_started = Instant::now();
                    if encoder.encode_passage(&text).is_err() {
                        failed += 1;
                    }
                    local.push(request_started.elapsed().as_secs_f64() * 1e6);
                }
                (local, failed)
            }));
        }
        for handle in handles {
            let (local, failed) = handle.join().expect("worker thread");
            latencies.extend(local);
            errors += failed;
        }
    });
    let elapsed = started.elapsed().as_secs_f64();
    let mut sorted = latencies.clone();
    json!({
        "clients": clients,
        "requests": latencies.len(),
        "requests_per_client": per_client,
        "p50_us": percentile(&mut sorted, 0.50),
        "p95_us": percentile(&mut sorted, 0.95),
        "p99_us": percentile(&mut sorted, 0.99),
        "throughput_rps": latencies.len() as f64 / elapsed.max(1e-9),
        "errors": errors,
        "error_rate": errors as f64 / latencies.len().max(1) as f64,
    })
}

fn build_text(words: usize) -> String {
    let mut parts = Vec::with_capacity(words);
    for index in 0..words {
        parts.push(WORDS[index % WORDS.len()]);
    }
    parts.join(" ")
}

fn percentile(values: &mut [f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let index = ((values.len() - 1) as f64 * p.clamp(0.0, 1.0)).round() as usize;
    values[index]
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.iter().sum::<f64>() / values.len() as f64
}

fn median_stage(
    values: &[alr_semantic::encoder::EncodeStages],
    pick: impl Fn(&alr_semantic::encoder::EncodeStages) -> f64,
) -> f64 {
    let mut items: Vec<f64> = values.iter().map(&pick).collect();
    percentile(&mut items, 0.50)
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|index| args.get(index + 1).cloned())
}

fn arg_usize(args: &[String], flag: &str) -> Option<usize> {
    arg_value(args, flag).and_then(|value| value.parse().ok())
}

fn git_revision() -> String {
    std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

fn rustc_version() -> String {
    std::process::Command::new("rustc")
        .arg("--version")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

fn split_rss((working, peak): (usize, usize)) -> Value {
    json!({"working_set_bytes": working, "peak_working_set_bytes": peak})
}

fn runtime_library() -> Value {
    let names = [
        "onnxruntime.dll",
        "libonnxruntime.so",
        "libonnxruntime.dylib",
    ];
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    if let Some(dir) = exe_dir {
        for name in names {
            let path = dir.join(name);
            if let Ok(metadata) = std::fs::metadata(&path) {
                return json!({"path": path.display().to_string(), "bytes": metadata.len()});
            }
        }
    }
    json!({"path": Value::Null, "bytes": Value::Null})
}

#[cfg(windows)]
mod memory {
    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(
            process: isize,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    pub fn rss() -> Option<(usize, usize)> {
        let mut counters = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            ..Default::default()
        };
        let ok =
            unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
        if ok == 0 {
            None
        } else {
            Some((counters.working_set_size, counters.peak_working_set_size))
        }
    }
}

#[cfg(not(windows))]
mod memory {
    pub fn rss() -> Option<(usize, usize)> {
        None
    }
}
