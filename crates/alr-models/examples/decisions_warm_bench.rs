//! Persistent, CPU-only development benchmark of the native Decisions API.
//! Model loading, request parsing, output serialization and network transport
//! are excluded from the timed inference samples. Repeated input caches are
//! deliberately warm. No artifact activation or action authorization.
use alr_models::{
    decisions::{evaluate_decisions, DecisionsEvalContext, DecisionsRequest, TrustTier},
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, hint::black_box, time::Instant};

#[derive(Deserialize)]
struct Case {
    id: String,
    primitive: String,
    request: DecisionsRequest,
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(
        args.len() == 4,
        "expected artifact, request inventory, warmup passes, measured passes"
    );
    let warmup: usize = args[2].to_string_lossy().parse()?;
    let passes: usize = args[3].to_string_lossy().parse()?;
    ensure!(
        (1..=100).contains(&warmup) && (2..=1000).contains(&passes),
        "invalid pass counts"
    );
    let input = fs::read(&args[1]).context("read benchmark requests")?;
    let mut cases: Vec<Case> = serde_json::from_slice(&input)?;
    ensure!(
        !cases.is_empty() && cases.len() <= 256,
        "invalid inventory size"
    );
    let mut ids = BTreeSet::new();
    for case in &mut cases {
        ensure!(
            !case.id.is_empty() && ids.insert(case.id.clone()),
            "duplicate case ID"
        );
        ensure!(
            case.request.questions.len() == 1,
            "one question per request required"
        );
        let question = case
            .request
            .questions
            .values()
            .next()
            .context("missing question")?;
        let kind = serde_json::to_value(question.question_type)?;
        ensure!(
            kind.as_str() == Some(case.primitive.as_str()),
            "primitive mismatch"
        );
        // Mirror the isolated research CLI's trust boundary. The benchmark
        // cannot attest caller-supplied internal or external trust.
        for item in &mut case.request.evidence {
            if !item.trust_tier.is_untrusted() {
                item.trust_tier = TrustTier::Unverified;
            }
        }
    }
    let t = Instant::now();
    let artifact = fs::read(&args[0]).context("read artifact")?;
    let read_ns = t.elapsed().as_nanos();
    let candidate_sha256 = hex::encode(Sha256::digest(&artifact));
    let t = Instant::now();
    let model = SemanticCompilerModel::from_bytes(&artifact).context("decode artifact")?;
    let decode_ns = t.elapsed().as_nanos();
    drop(artifact);
    let ctx = DecisionsEvalContext {
        semantic_model: Some(&model),
        ..Default::default()
    };
    let mut digests = vec![String::new(); cases.len()];
    let mut timings = vec![Vec::<u64>::with_capacity(passes); cases.len()];
    let t_wall = Instant::now();
    let mut measured_start = None;
    for pass in 0..warmup + passes {
        if pass == warmup {
            measured_start = Some(Instant::now());
        }
        for step in 0..cases.len() {
            // Rotate the starting case and alternate direction deterministically.
            let index = if pass % 2 == 0 {
                (pass + step) % cases.len()
            } else {
                (pass + cases.len() - step) % cases.len()
            };
            let case = &cases[index];
            let t = Instant::now();
            let response = black_box(evaluate_decisions(black_box(&case.request), &ctx)?);
            let elapsed = u64::try_from(t.elapsed().as_nanos())?;
            ensure!(
                !response.action_authorized
                    && response.answers.values().all(|a| !a.action_authorized),
                "unexpected action authorization"
            );
            let digest = hex::encode(Sha256::digest(serde_json::to_vec(&response.answers)?));
            if digests[index].is_empty() {
                digests[index] = digest;
            } else {
                ensure!(
                    digests[index] == digest,
                    "non-deterministic answer for {}",
                    case.id
                );
            }
            if pass >= warmup {
                timings[index].push(elapsed);
            }
        }
    }
    let measured_wall_ns = measured_start
        .context("missing measurement")?
        .elapsed()
        .as_nanos();
    let rows: Vec<_> = cases.iter().enumerate().map(|(i, case)| json!({
        "id": case.id, "primitive": case.primitive, "answer_sha256": digests[i], "latency_ns": timings[i],
    })).collect();
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({
            "research_only": true, "formal_qualification": false, "action_authorized": false,
            "debug_assertions": cfg!(debug_assertions), "candidate_sha256": candidate_sha256,
            "request_sha256": hex::encode(Sha256::digest(&input)), "warmup_passes": warmup,
            "measured_passes": passes, "model_read_ns": read_ns, "model_decode_ns": decode_ns,
            "loop_wall_ns": t_wall.elapsed().as_nanos(), "measured_wall_ns": measured_wall_ns, "cases": rows,
        }),
    )?;
    Ok(())
}
