//! Batch research probe for per-record/per-rubric Score attribution.
//! It never serves decisions, mutates artifacts, or authorizes actions.
use alr_models::{
    decisions::{research_score_document_windows, DecisionsRequest},
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};

#[derive(Deserialize)]
struct Case {
    id: String,
    request: DecisionsRequest,
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    anyhow::ensure!(args.len() == 2, "expected artifact and corpus JSON paths");
    let artifact = fs::read(&args[0]).context("read candidate artifact")?;
    let model = SemanticCompilerModel::from_bytes(&artifact).context("decode candidate")?;
    let raw = fs::read(&args[1]).context("read corpus requests")?;
    let cases: Vec<Case> = serde_json::from_slice(&raw).context("decode corpus requests")?;
    anyhow::ensure!(!cases.is_empty(), "empty Score corpus");

    let mut results = Vec::with_capacity(cases.len());
    for case in cases {
        let result = research_score_document_windows(&case.request, &model)
            .with_context(|| format!("research Score windows for {}", case.id))?;
        anyhow::ensure!(
            result["action_authorized"] == false,
            "research probe authorized an action"
        );
        results.push(json!({"id": case.id, "result": result}));
    }

    let output = json!({
        "research_only": true,
        "formal_qualification": false,
        "action_authorized": false,
        "candidate_sha256": hex::encode(Sha256::digest(&artifact)),
        "request_sha256": hex::encode(Sha256::digest(&raw)),
        "cases": results,
    });
    serde_json::to_writer(std::io::stdout().lock(), &output)?;
    Ok(())
}
