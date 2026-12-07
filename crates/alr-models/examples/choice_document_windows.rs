//! Isolated developer probe; no production activation or capability grants.
use alr_models::{
    decisions::{research_choice_document_windows, DecisionsRequest},
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::Result;
use serde_json::json;
use sha2::{Digest, Sha256};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(args.len() == 2, "expected artifact and request");
    let raw = std::fs::read(&args[0])?;
    let model = SemanticCompilerModel::from_bytes(&raw)?;
    let req_raw = std::fs::read(&args[1])?;
    let request: DecisionsRequest = serde_json::from_slice(&req_raw)?;
    let result = research_choice_document_windows(&request, &model)?;
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({"candidate_sha256":hex::encode(Sha256::digest(&raw)),"request_sha256":hex::encode(Sha256::digest(&req_raw)),"result":result}),
    )?;
    Ok(())
}
