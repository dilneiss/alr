//! Offline structured fact probe. No model, serving endpoint or authorization.
use alr_models::{
    decisions::check_json_depth,
    research_typed_facts::{evaluate_typed_facts, TypedFactCase},
};
use anyhow::Result;
use serde_json::json;
use sha2::{Digest, Sha256};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(args.len() == 1, "expected batch input");
    anyhow::ensure!(
        std::fs::metadata(&args[0])?.len() <= 8 * 1024 * 1024,
        "input too large"
    );
    let raw = std::fs::read(&args[0])?;
    check_json_depth(&serde_json::from_slice(&raw)?, 24)?;
    let cases: Vec<TypedFactCase> = serde_json::from_slice(&raw)?;
    anyhow::ensure!(
        !cases.is_empty() && cases.len() <= 512,
        "invalid batch size"
    );
    let outcomes = cases
        .iter()
        .map(evaluate_typed_facts)
        .collect::<Result<Vec<_>>>()?;
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({"request_sha256":hex::encode(Sha256::digest(&raw)),"outcomes":outcomes,"research_only":true,"formal_qualification":false,"action_authorized":false}),
    )?;
    Ok(())
}
