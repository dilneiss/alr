//! Research-only, source-reproducible extractor for directional pair features.
//! No inference activation, gold input, or production side effects.
#[cfg(feature = "research-diagnostics")]
fn main() -> anyhow::Result<()> {
    use alr_models::semantic_compiler::SemanticCompilerModel;
    use anyhow::{ensure, Context};
    use serde::Deserialize;
    use sha2::{Digest, Sha256};

    #[derive(Deserialize)]
    struct Group {
        text: String,
        levels: Vec<String>,
    }

    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(args.len() == 2, "expected artifact and request JSON");
    let artifact = std::fs::read(&args[0])?;
    let input = std::fs::read(&args[1])?;
    let model = SemanticCompilerModel::from_bytes(&artifact)?;
    let spec = model.spec.v95.as_ref().context("missing semantic branch")?;
    let groups: Vec<Group> = serde_json::from_slice(&input)?;
    ensure!(
        !groups.is_empty() && groups.len() <= 4096,
        "invalid batch size"
    );
    let mut features = Vec::with_capacity(groups.len());
    for group in groups {
        ensure!(
            !group.levels.is_empty() && group.levels.len() <= 32,
            "invalid criterion count"
        );
        let rows = spec.research_ordinal_pair_features(&model, &group.text, &group.levels);
        ensure!(
            rows.iter()
                .all(|row| row.len() == 45 && row.iter().all(|v| v.is_finite())),
            "invalid directional pair features"
        );
        features.push(rows);
    }
    serde_json::to_writer(
        std::io::stdout().lock(),
        &serde_json::json!({
            "candidate_sha256": hex::encode(Sha256::digest(&artifact)),
            "request_sha256": hex::encode(Sha256::digest(&input)),
            "features": features,
        }),
    )?;
    Ok(())
}

#[cfg(not(feature = "research-diagnostics"))]
fn main() {
    eprintln!("criterion_relation_features requires research-diagnostics");
    std::process::exit(2);
}
