//! Stage cost measurements on the exact frozen warm workload. Separate from
//! uninstrumented latency and throughput measurements.
use alr_models::{
    decision_stage_profile as profiler,
    decisions::{evaluate_decisions, DecisionsEvalContext, DecisionsRequest, TrustTier},
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs};

#[derive(Deserialize)]
struct Case {
    id: String,
    primitive: String,
    request: DecisionsRequest,
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(args.len() == 4, "artifact, requests, warmup, passes");
    let warmup: usize = args[2].to_string_lossy().parse()?;
    let passes: usize = args[3].to_string_lossy().parse()?;
    ensure!(
        (1..=50).contains(&warmup) && (1..=100).contains(&passes),
        "invalid pass counts"
    );
    let artifact = fs::read(&args[0])?;
    let input = fs::read(&args[1])?;
    let model = SemanticCompilerModel::from_bytes(&artifact)?;
    let ctx = DecisionsEvalContext {
        semantic_model: Some(&model),
        ..Default::default()
    };
    let mut cases: Vec<Case> = serde_json::from_slice(&input)?;
    ensure!(!cases.is_empty() && cases.len() <= 256, "invalid inventory");
    for case in &mut cases {
        for item in &mut case.request.evidence {
            if !item.trust_tier.is_untrusted() {
                item.trust_tier = TrustTier::Unverified;
            }
        }
    }
    let mut results = BTreeMap::new();
    for case in &cases {
        let mut hash = None;
        for _ in 0..warmup {
            let response = evaluate_decisions(&case.request, &ctx)?;
            ensure!(
                !response.action_authorized
                    && response.answers.values().all(|a| !a.action_authorized),
                "authorization violation"
            );
            hash = Some(hex::encode(Sha256::digest(serde_json::to_vec(
                &response.answers,
            )?)));
        }
        profiler::begin();
        for _ in 0..passes {
            let response = evaluate_decisions(&case.request, &ctx)?;
            ensure!(
                !response.action_authorized
                    && response.answers.values().all(|a| !a.action_authorized),
                "authorization violation"
            );
            ensure!(
                Some(hex::encode(Sha256::digest(serde_json::to_vec(
                    &response.answers
                )?)))
                    == hash,
                "unstable answer"
            );
        }
        let stages = profiler::finish();
        results.insert(
            &case.id,
            json!({"primitive":case.primitive,"answer_sha256":hash,"stages":stages}),
        );
    }
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({"development_only":true,"artifact_sha256":hex::encode(Sha256::digest(&artifact)),"request_sha256":hex::encode(Sha256::digest(&input)),"passes":passes,"warmup":warmup,"cases":results}),
    )?;
    Ok(())
}
