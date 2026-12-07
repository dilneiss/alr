//! Offline C57 training and paired evaluation; no artifact activation.
use alr_models::{
    decisions::check_json_depth,
    research_conditions::{evaluate_contrastive_conditions, PremiseContrast, ScopedConditionCase},
    research_premise_alignment::{evaluate_premise_alignment, PairExample, PremiseModel},
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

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
        "expected training, evaluation, frozen model"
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
    let train: Vec<PairExample> = serde_json::from_slice(&train_raw)?;
    let cases: Vec<Case> = serde_json::from_slice(&test_raw)?;
    ensure!((1..=1024).contains(&cases.len()), "invalid evaluation size");
    let artifact = std::fs::read(&args[2])?;
    let model = SemanticCompilerModel::from_bytes(&artifact)?;
    let head = PremiseModel::learn(&model, &train)?;
    // Verify matching symmetry and polarity antisymmetry on every fit pair.
    let mut max_symmetry_error = 0.0_f64;
    for e in &train {
        let a = head.score(&model, &e.proposition, &e.opposite, &e.evidence)?;
        let b = head.score(&model, &e.opposite, &e.proposition, &e.evidence)?;
        max_symmetry_error = max_symmetry_error
            .max((a.match_logit - b.match_logit).abs())
            .max((a.polarity_logit + b.polarity_logit).abs());
    }
    ensure!(
        max_symmetry_error <= 1e-12,
        "hypothesis exchange symmetry failed"
    );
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
        let proposed = evaluate_premise_alignment(&c.request, &c.contrasts, &model, &head)?;
        ensure!(
            outcomes
                .insert(c.id, json!({"baseline":baseline,"proposed":proposed}))
                .is_none(),
            "duplicate case ID"
        );
    }
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({"research_only":true,"formal_qualification":false,"action_authorized":false,"training_sha256":sha(&train_raw),"request_sha256":sha(&test_raw),"candidate_sha256":sha(&artifact),"source_snapshot":option_env!("ALR_SOURCE_SNAPSHOT"),"max_symmetry_error":max_symmetry_error,"outcomes":outcomes}),
    )?;
    Ok(())
}
