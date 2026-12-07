//! Batch research probe for typed, scoped conditions. No artifact activation.
use alr_models::{
    decisions::check_json_depth,
    research_conditions::{
        evaluate_scoped_conditions, evaluate_scoped_conditions_with_model, ScopedConditionCase,
    },
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::Result;
use serde_json::json;
use sha2::{Digest, Sha256};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        (1..=2).contains(&args.len()),
        "expected batch input path and optional model artifact"
    );
    anyhow::ensure!(
        std::fs::metadata(&args[0])?.len() <= 8 * 1024 * 1024,
        "input too large"
    );
    let raw = std::fs::read(&args[0])?;
    let value: serde_json::Value = serde_json::from_slice(&raw)?;
    check_json_depth(&value, 24)?;
    let cases: Vec<ScopedConditionCase> = serde_json::from_value(value)?;
    anyhow::ensure!(
        !cases.is_empty() && cases.len() <= 512,
        "invalid batch size"
    );
    let model_raw = args.get(1).map(std::fs::read).transpose()?;
    let model = model_raw
        .as_deref()
        .map(SemanticCompilerModel::from_bytes)
        .transpose()?;
    let outcomes = cases
        .iter()
        .map(|case| match &model {
            Some(m) => evaluate_scoped_conditions_with_model(case, m),
            None => evaluate_scoped_conditions(case),
        })
        .collect::<Result<Vec<_>>>()?;
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({"request_sha256":hex::encode(Sha256::digest(&raw)),"candidate_sha256":model_raw.as_ref().map(|v|hex::encode(Sha256::digest(v))),"outcomes":outcomes,"research_only":true,"formal_qualification":false,"action_authorized":false}),
    )?;
    Ok(())
}
