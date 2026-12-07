//! Isolated synthetic research driver. Config is trusted test input, never a
//! production secret store or an externally accessible endpoint.
use alr_models::{
    research_authenticated_records::{SignedCase, Verifier},
    research_schema_adapter::PinnedSchema,
};
use anyhow::Result;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    tenant: String,
    source: String,
    key_id: String,
    key_hex: String,
    schema_sha256: String,
    capacity: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    now: i64,
    input: SignedCase,
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        args.len() == 3 || (cfg!(feature = "research-durable-replay") && args.len() == 5),
        "expected schema, trusted test config, steps, optional ledger path and create/open mode"
    );
    for (path, limit) in args.iter().zip([65536, 4096, 8 * 1024 * 1024]) {
        anyhow::ensure!(std::fs::metadata(path)?.len() <= limit, "input too large");
    }
    let c: Config = serde_json::from_slice(&std::fs::read(&args[1])?)?;
    let schema = PinnedSchema::load(&std::fs::read(&args[0])?, &c.schema_sha256)?;
    let key: [u8; 32] = hex::decode(c.key_hex)?
        .try_into()
        .map_err(|_| anyhow::anyhow!("expected 32-byte key"))?;
    let mut verifier = Verifier::new(c.tenant, c.source, c.key_id, key, schema, c.capacity)?;
    #[cfg(feature = "research-durable-replay")]
    if args.len() == 5 {
        anyhow::ensure!(
            matches!(args[4].as_str(), "create" | "open"),
            "invalid ledger mode"
        );
        verifier =
            verifier.with_durable_replay(std::path::Path::new(&args[3]), args[4] == "create")?;
    }
    let raw = std::fs::read(&args[2])?;
    let steps: Vec<Step> = serde_json::from_slice(&raw)?;
    anyhow::ensure!((1..=512).contains(&steps.len()), "invalid step count");
    let outcomes: Vec<_> = steps
        .iter()
        .map(|s| match verifier.evaluate(&s.input, s.now) {
            Ok(out) => json!({"accepted":true,"result":out}),
            Err(e) => json!({"accepted":false,"error":e.to_string()}),
        })
        .collect();
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({"request_sha256":hex::encode(Sha256::digest(&raw)),"research_only":true,"formal_qualification":false,"action_authorized":false,"outcomes":outcomes}),
    )?;
    Ok(())
}
