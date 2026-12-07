//! Offline schema-pinned input probe.
use alr_models::{
    decisions::check_json_depth,
    research_schema_adapter::{evaluate_schema_case, PinnedSchema},
    research_typed_facts::TypedFactCase,
};
use anyhow::Result;
use serde_json::json;
use sha2::{Digest, Sha256};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        args.len() == 3,
        "expected schema path, pinned schema SHA-256, batch path"
    );
    anyhow::ensure!(
        std::fs::metadata(&args[0])?.len() <= 65536
            && std::fs::metadata(&args[2])?.len() <= 8 * 1024 * 1024,
        "input too large"
    );
    let schema = PinnedSchema::load(&std::fs::read(&args[0])?, &args[1])?;
    let raw = std::fs::read(&args[2])?;
    check_json_depth(&serde_json::from_slice(&raw)?, 24)?;
    let cases: Vec<TypedFactCase> = serde_json::from_slice(&raw)?;
    anyhow::ensure!((1..=512).contains(&cases.len()), "invalid batch size");
    let outcomes = cases
        .iter()
        .map(|c| evaluate_schema_case(&schema, c))
        .collect::<Result<Vec<_>>>()?;
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({"request_sha256":hex::encode(Sha256::digest(&raw)),"schema_sha256":args[1],"research_only":true,"formal_qualification":false,"action_authorized":false,"outcomes":outcomes}),
    )?;
    Ok(())
}
