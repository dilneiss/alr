//! Synthetic correctness and latency diagnostic for model-free Decisions.
//! Run with `cargo run --release --locked -p alr-models --example symbolic_decisions_bench`.
use alr_models::decisions::{evaluate_decisions, DecisionsEvalContext, DecisionsRequest};
use anyhow::{ensure, Result};
use serde_json::{json, Value};
use std::{hint::black_box, time::Instant};

fn request(records: &[&str], claim: &str) -> Result<DecisionsRequest> {
    let evidence: Vec<_> = records
        .iter()
        .enumerate()
        .map(|(i, excerpt)| {
            json!({
                "id": format!("record_{i}"), "excerpt": excerpt, "subject_id": "synthetic_account",
                "trust_tier": "verified_internal", "published_at": "2026-12-01T00:00:00Z",
                "retrieved_at": "2026-12-01T00:00:00Z", "valid_from": "2026-01-01T00:00:00Z",
                "valid_until": "2026-12-31T23:59:59Z"
            })
        })
        .collect();
    Ok(serde_json::from_value(
        json!({"profile": "fast", "reference_time": "2026-12-02T00:00:00Z", "evidence": evidence, "questions": {"q": {"type": "noul", "proposition": claim}}}),
    )?)
}

fn main() -> Result<()> {
    let samples = 1000usize;
    let cases = [
        (
            "direct_true",
            vec!["The card 101 is active.", "The terminal 202 is online."],
            "The card 101 is active",
            "TRUE",
        ),
        (
            "direct_false",
            vec!["The card 101 is inactive.", "The terminal 202 is online."],
            "The card 101 is active",
            "FALSE",
        ),
        (
            "joint_entailment",
            vec![
                "The card 101 is active or valid.",
                "The card 101 is invalid.",
            ],
            "The card 101 is active",
            "TRUE",
        ),
        (
            "joint_inconsistency",
            vec![
                "The card 101 is active.",
                "The card 101 is inactive or valid.",
                "The card 101 is invalid.",
            ],
            "The card 101 is active",
            "UNKNOWN",
        ),
        (
            "ambiguous",
            vec![
                "The card 101 is active or valid.",
                "The terminal 202 is online.",
            ],
            "The card 101 is active",
            "UNKNOWN",
        ),
        (
            "mixed_context",
            vec![
                "The card 101 is active.",
                "The service desk handles customer requests.",
            ],
            "The card 101 is active",
            "TRUE",
        ),
    ];
    let mut rows = Vec::new();
    let context = DecisionsEvalContext::default();
    for (name, records, claim, expected) in cases {
        let input = request(&records, claim)?;
        let mut reversed = input.clone();
        reversed.evidence.reverse();
        for req in [&input, &reversed] {
            let response = evaluate_decisions(req, &context)?;
            let answer = &response.answers["q"];
            ensure!(
                answer.state.as_deref() == Some(expected)
                    && !answer.action_authorized
                    && !response.action_authorized,
                "{name}: unexpected result {answer:?}"
            );
        }
        for _ in 0..50 {
            black_box(evaluate_decisions(&input, &context)?);
        }
        let mut timings = Vec::with_capacity(samples);
        for i in 0..samples {
            let req = if i % 2 == 0 { &input } else { &reversed };
            let start = Instant::now();
            let response = black_box(evaluate_decisions(black_box(req), &context)?);
            timings.push(start.elapsed().as_nanos() as u64);
            ensure!(
                response.answers["q"].state.as_deref() == Some(expected)
                    && !response.answers["q"].action_authorized
                    && !response.action_authorized,
                "{name}: iteration {i} failed"
            );
        }
        timings.sort_unstable();
        let percentile = |p: usize| timings[(samples * p).div_ceil(100) - 1] as f64 / 1000.0;
        rows.push(json!({"case": name, "expected": expected, "correct": samples, "samples": samples, "p50_us": percentile(50), "p95_us": percentile(95), "p99_us": percentile(99)}));
    }
    let report: Value = json!({"synthetic_only": true, "model_free": true, "profile": "fast", "debug_assertions": cfg!(debug_assertions), "warmup_per_case": 50, "cases": rows, "action_authorized": false});
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
