//! V8.8 deterministic mutation campaign.
//!
//! This is **not** coverage-guided fuzzing and is not presented as such. It
//! mutates real seeds (a promoted ALRKA1 artifact, a persisted learning state,
//! valid dynamic-choice and rubric payloads, natural-language Noul inputs) with a
//! seeded xorshift generator and asserts that every parser returns an error or a
//! value, never a panic. Panics are caught and the offending input is written to
//! the crash directory for a regression fixture.
//!
//! Build/run:
//!   cargo run --release -p alr-models --example v8_8_mutation -- \
//!     --iterations 20000 --out data/audit/v8/v8.8-fuzzing.json

use serde_json::{json, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::time::Instant;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, limit: usize) -> usize {
        if limit == 0 {
            0
        } else {
            (self.next() % limit as u64) as usize
        }
    }
}

fn mutate(seed: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut out = seed.to_vec();
    if out.is_empty() {
        return out;
    }
    match rng.below(6) {
        0 => {
            for _ in 0..1 + rng.below(8) {
                let index = rng.below(out.len());
                out[index] ^= 1 << rng.below(8);
            }
        }
        1 => {
            let keep = rng.below(out.len());
            out.truncate(keep);
        }
        2 => {
            let start = rng.below(out.len());
            let length = 1 + rng.below((out.len() - start).min(64));
            let slice = out[start..start + length].to_vec();
            let at = rng.below(out.len());
            out.splice(at..at, slice);
        }
        3 => {
            let at = rng.below(out.len());
            let length = 1 + rng.below(16);
            let bytes: Vec<u8> = (0..length).map(|_| rng.next() as u8).collect();
            out.splice(at..at, bytes);
        }
        4 => {
            let start = rng.below(out.len());
            let length = 1 + rng.below((out.len() - start).min(128));
            for byte in &mut out[start..start + length] {
                *byte = if rng.next().is_multiple_of(2) {
                    0x00
                } else {
                    0xff
                };
            }
        }
        _ => {
            let length = 1 + rng.below(32);
            out.extend((0..length).map(|_| rng.next() as u8));
        }
    }
    out
}

fn run_case(
    name: &str,
    input: &[u8],
    rng: &mut Rng,
    panics: &mut Vec<Value>,
    crash_dir: &PathBuf,
) -> (u64, u64) {
    let started = Instant::now();
    let outcome = match name {
        "artifact_alrka1" => catch_unwind(AssertUnwindSafe(|| {
            let _ = alr_models::knowledge_artifact::KnowledgeArtifact::from_bytes(input);
        })),
        "learning_state_json" => catch_unwind(AssertUnwindSafe(|| {
            let _: Result<Value, _> = serde_json::from_slice(input);
        })),
        "choice_criteria" => catch_unwind(AssertUnwindSafe(|| {
            if let Ok(value) = serde_json::from_slice::<Value>(input) {
                let _ = alr_models::dynamic_choice::candidates_from_criteria(&value);
            }
        })),
        "score_rubric" => catch_unwind(AssertUnwindSafe(|| {
            if let Ok(value) = serde_json::from_slice::<Value>(input) {
                let _ = alr_models::dynamic_score::parse_rubric(&value);
            }
        })),
        "noul_state" => catch_unwind(AssertUnwindSafe(|| {
            let text = String::from_utf8_lossy(input);
            let _ = alr_models::noul_evidence::assess(&text, "was the refund issued?");
        })),
        _ => unreachable!(),
    };
    let elapsed = started.elapsed().as_micros() as u64;
    if outcome.is_err() {
        let path = crash_dir.join(format!("{}-{}.bin", name, rng.next()));
        let _ = std::fs::create_dir_all(crash_dir);
        let _ = std::fs::write(&path, input);
        panics.push(
            json!({"target": name, "crash_file": path.display().to_string(),
                           "bytes": input.len()}),
        );
    }
    (elapsed, if outcome.is_err() { 1 } else { 0 })
}

fn main() {
    let mut iterations = 20_000usize;
    let mut out = PathBuf::from("data/audit/v8/v8.8-fuzzing.json");
    let mut artifact_seed = PathBuf::from("target/v88-recovery/pristine");
    let mut learning_seed = PathBuf::from("target/v88-recovery/pristine/data/learning-root");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--iterations" => {
                iterations = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(iterations)
            }
            "--out" => out = PathBuf::from(args.next().unwrap_or_default()),
            "--artifact-dir" => artifact_seed = PathBuf::from(args.next().unwrap_or_default()),
            "--learning-dir" => learning_seed = PathBuf::from(args.next().unwrap_or_default()),
            other => eprintln!("unknown argument: {other}"),
        }
    }

    let artifact = walk_ext(&artifact_seed, "alrka").and_then(|path| std::fs::read(path).ok());

    let learning_state =
        walk(&learning_seed, "state.json").and_then(|path| std::fs::read(path).ok());

    let choice_seed = br#"{"duplicate_charge":"a payment processed more than once","refund_delay":"a refund has not arrived","blocked_card":"the card cannot be used because it is blocked"}"#.to_vec();
    let rubric_seed = br#"{"levels":["no impact","minor inconvenience","degraded service","outage","total outage"],"min":0,"max":4}"#.to_vec();
    let noul_seed = b"The parcel was not delivered. The carrier says the address was wrong; the customer confirms the address is correct.".to_vec();

    let mut targets: Vec<(&str, Vec<u8>)> = vec![
        ("choice_criteria", choice_seed),
        ("score_rubric", rubric_seed),
        ("noul_state", noul_seed),
    ];
    if let Some(ref seed) = artifact {
        targets.push(("artifact_alrka1", seed.clone()));
    }
    if let Some(ref seed) = learning_state {
        targets.push(("learning_state_json", seed.clone()));
    }

    let crash_dir = PathBuf::from("data/audit/v8/v8.8-fuzz-crashes");
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut stats: Vec<Value> = Vec::new();
    let mut panics: Vec<Value> = Vec::new();
    let started = Instant::now();

    for (name, seed) in &targets {
        let mut max_us = 0u64;
        let mut crashes = 0u64;
        for _ in 0..iterations {
            let input = mutate(seed, &mut rng);
            let (elapsed, crashed) = run_case(name, &input, &mut rng, &mut panics, &crash_dir);
            max_us = max_us.max(elapsed);
            crashes += crashed;
        }
        stats.push(json!({
            "target": name,
            "seed_bytes": seed.len(),
            "iterations": iterations,
            "max_case_us": max_us,
            "panics": crashes,
        }));
    }

    let total = iterations * targets.len();
    let payload = json!({
        "method": "deterministic seeded mutation campaign (xorshift64), not coverage-guided fuzzing",
        "iterations_per_target": iterations,
        "iterations_total": total,
        "elapsed_s": started.elapsed().as_secs_f64(),
        "targets": stats,
        "panics": panics,
        "seeds": {
            "artifact": artifact.is_some(),
            "learning_state": learning_state.is_some(),
            "dynamic_choice": true,
            "dynamic_score": true,
            "noul_state": true,
        },
        "not_covered": [
            "ALRCS1/ALRCS2 compiled-skill parser: no serialized seed was available on this host",
            "ALRKV1 compact-verifier parser: no trained verifier artifact was available on this host",
            "coverage feedback: cargo-fuzz is unavailable (no clang/nightly on this host)"
        ],
        "limitations": [
            "mutation probability is uniform; deep structural paths are exercised less often than with coverage guidance",
            "a panic is captured in-process; an abort or OOM would terminate the harness and is not silently counted",
        ],
    });
    if let Some(parent) = out.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(
        &out,
        serde_json::to_vec_pretty(&payload).expect("serialize"),
    )
    .expect("write evidence");
    println!(
        "{} iterations across {} targets, {} panics, {:.1}s",
        total,
        targets.len(),
        panics.len(),
        started.elapsed().as_secs_f64()
    );
}

fn walk_ext(dir: &PathBuf, extension: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = walk_ext(&path, extension) {
                return Some(found);
            }
        } else if path.extension().and_then(|value| value.to_str()) == Some(extension) {
            return Some(path);
        }
    }
    None
}

fn walk(dir: &PathBuf, needle: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = walk(&path, needle) {
                return Some(found);
            }
        } else if path.file_name().and_then(|value| value.to_str()) == Some(needle) {
            return Some(path);
        }
    }
    None
}
