//! Scoped research replay with normalized text and external lexical scores.
use alr_models::research_quantized_head::QuantizedHead;
use alr_models::research_relation_features::{
    structural_features, SelectivePolicy, StructuralScaler,
};
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, Read, Write};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    scaler: StructuralScaler,
    policy: SelectivePolicy,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    premise: String,
    hypothesis: String,
    lexical: f64,
}

fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    anyhow::ensure!(
        args.len() == 5,
        "usage: relation_feature_replay HEAD SHA256 CONFIG SHA256"
    );
    let digest: [u8; 32] = hex::decode(&args[2])?
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid digest length"))?;
    let head = QuantizedHead::load(std::fs::File::open(&args[1])?, digest)?;
    anyhow::ensure!(
        head.coefficient_count() == 13,
        "wrong structural dimensions"
    );
    let mut raw = Vec::new();
    std::fs::File::open(&args[3])?
        .take(65537)
        .read_to_end(&mut raw)?;
    anyhow::ensure!(
        raw.len() <= 65536 && hex::encode(Sha256::digest(&raw)) == args[4],
        "invalid config snapshot"
    );
    let config: Config = serde_json::from_slice(&raw)?;
    let mut input = io::stdin().lock();
    let mut output = io::BufWriter::new(io::stdout().lock());
    let mut line = String::new();
    loop {
        line.clear();
        let n = (&mut input).take(262145).read_line(&mut line)?;
        if n == 0 {
            break;
        }
        anyhow::ensure!(n <= 262144, "oversized row");
        let row: Row = serde_json::from_str(&line)?;
        let features = structural_features(&row.premise, &row.hypothesis)?;
        let scaled = config.scaler.transform(features)?;
        let p = head.probability(&scaled)?;
        let decision = config.policy.decide(p, row.lexical)?;
        serde_json::to_writer(
            &mut output,
            &serde_json::json!({"features":features,"scaled":scaled,"probability":p,"decision":decision}),
        )?;
        writeln!(output)?;
    }
    output.flush()?;
    Ok(())
}
