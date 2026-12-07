//! Isolated developer probe; does not serve or authorize aggregate decisions.
use alr_models::{
    decisions::{research_score_document_windows, DecisionsRequest},
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::Result;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(args.len() == 2, "expected artifact and request");
    let raw = std::fs::read(&args[0])?;
    let model = SemanticCompilerModel::from_bytes(&raw)?;
    let req_raw = std::fs::read(&args[1])?;
    #[derive(Deserialize)]
    struct Group {
        text: String,
        levels: Vec<String>,
    }
    // Training input is explicitly an array; the registered request path is
    // still a normal Decisions object. Both use exactly the same features.
    if let Ok(groups) = serde_json::from_slice::<Vec<Group>>(&req_raw) {
        let spec = model
            .spec
            .v95
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("missing semantic representation"))?;
        let rows = groups
            .iter()
            .map(|g| spec.research_ordinal_pair_features(&model, &g.text, &g.levels))
            .collect::<Vec<_>>();
        anyhow::ensure!(
            rows.iter().flatten().flatten().all(|v| v.is_finite()),
            "nonfinite training feature"
        );
        serde_json::to_writer(
            std::io::stdout().lock(),
            &json!({"candidate_sha256":hex::encode(Sha256::digest(&raw)),"request_sha256":hex::encode(Sha256::digest(&req_raw)),"features":rows}),
        )?;
        return Ok(());
    }
    let request: DecisionsRequest = serde_json::from_slice(&req_raw)?;
    let result = research_score_document_windows(&request, &model)?;
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({"source_snapshot":option_env!("ALR_SOURCE_SNAPSHOT"),"candidate_sha256":hex::encode(Sha256::digest(&raw)),"request_sha256":hex::encode(Sha256::digest(&req_raw)),"result":result}),
    )?;
    Ok(())
}
