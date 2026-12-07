//! C58 offline paired coverage probe, without production activation.
use alr_models::{
    decisions::check_json_depth,
    research_conditions::{evaluate_contrastive_conditions, PremiseContrast, ScopedConditionCase},
    research_evidence_coverage::{evaluate_evidence_coverage, RetrievalModel},
    research_premise_alignment::{PairExample, PremiseModel},
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Training {
    polarity: Vec<PairExample>,
    retrieval: Vec<PairExample>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    request: ScopedConditionCase,
    contrasts: Vec<PremiseContrast>,
}
fn sha(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        args.len() == 3,
        "expected training, evaluation and frozen model"
    );
    ensure!(
        std::fs::metadata(&args[0])?.len() <= 2 * 1024 * 1024
            && std::fs::metadata(&args[1])?.len() <= 16 * 1024 * 1024,
        "inventory too large"
    );
    let train_raw = std::fs::read(&args[0])?;
    let test_raw = std::fs::read(&args[1])?;
    for raw in [&train_raw, &test_raw] {
        check_json_depth(&serde_json::from_slice(raw)?, 32)?;
    }
    let training: Training = serde_json::from_slice(&train_raw)?;
    let cases: Vec<Case> = serde_json::from_slice(&test_raw)?;
    ensure!((1..=1024).contains(&cases.len()), "invalid case inventory");
    let artifact = std::fs::read(&args[2])?;
    let model = SemanticCompilerModel::from_bytes(&artifact)?;
    let polarity = PremiseModel::learn(&model, &training.polarity)?;
    let retrieval = RetrievalModel::learn(&model, &training.retrieval)?;
    let mut outcomes = BTreeMap::new();
    for c in cases {
        ensure!(!c.id.is_empty() && c.id.len() <= 128, "invalid case ID");
        for r in &c.request.evidence {
            ensure!(
                r.sha256.as_deref() == Some(sha(r.excerpt.as_bytes()).as_str()),
                "record digest mismatch"
            );
        }
        let baseline = evaluate_contrastive_conditions(&c.request, &c.contrasts, None)?;
        let coverage =
            evaluate_evidence_coverage(&c.request, &c.contrasts, &model, &polarity, &retrieval)?;
        ensure!(
            outcomes
                .insert(c.id, json!({"baseline":baseline,"coverage":coverage}))
                .is_none(),
            "duplicate case ID"
        );
    }
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({"research_only":true,"formal_qualification":false,"action_authorized":false,"training_sha256":sha(&train_raw),"request_sha256":sha(&test_raw),"candidate_sha256":sha(&artifact),"source_snapshot":option_env!("ALR_SOURCE_SNAPSHOT"),"outcomes":outcomes}),
    )?;
    Ok(())
}
