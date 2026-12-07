//! Offline guarded Choice probe; no serving or artifact activation.
use alr_models::{
    decisions::check_json_depth,
    research_guarded_choice::{GuardedChoiceRequest, PinnedChoicePolicy},
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    digest: String,
    tenant: String,
    policy_json: String,
    schema_json: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    request: GuardedChoiceRequest,
}
fn sha(raw: &[u8]) -> String {
    hex::encode(Sha256::digest(raw))
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        (3..=4).contains(&args.len()),
        "expected pins, requests, trusted time and optional model"
    );
    ensure!(
        std::fs::metadata(&args[0])?.len() <= 2 * 1024 * 1024
            && std::fs::metadata(&args[1])?.len() <= 16 * 1024 * 1024,
        "inventory too large"
    );
    let pins_raw = std::fs::read(&args[0])?;
    let requests_raw = std::fs::read(&args[1])?;
    for raw in [&pins_raw, &requests_raw] {
        check_json_depth(&serde_json::from_slice(raw)?, 32)?;
    }
    let pins: Vec<Pin> = serde_json::from_slice(&pins_raw)?;
    ensure!((1..=64).contains(&pins.len()), "invalid pin count");
    let mut policies = BTreeMap::new();
    for pin in pins {
        let policy = PinnedChoicePolicy::load(
            pin.policy_json.as_bytes(),
            &pin.digest,
            &pin.tenant,
            pin.schema_json.as_bytes(),
        )?;
        ensure!(
            policies.insert(pin.digest, policy).is_none(),
            "duplicate policy digest"
        );
    }
    let cases: Vec<Case> = serde_json::from_slice(&requests_raw)?;
    ensure!((1..=1024).contains(&cases.len()), "invalid case count");
    let model_raw = args.get(3).map(std::fs::read).transpose()?;
    let model = model_raw
        .as_deref()
        .map(SemanticCompilerModel::from_bytes)
        .transpose()?;
    let mut outcomes = BTreeMap::new();
    for case in cases {
        ensure!(
            !case.id.is_empty() && case.id.len() <= 128,
            "invalid case ID"
        );
        let policy = policies
            .get(&case.request.policy_sha256)
            .ok_or_else(|| anyhow::anyhow!("policy not pinned"))?;
        ensure!(
            outcomes
                .insert(
                    case.id,
                    policy.evaluate(&case.request, &args[2], model.as_ref())?
                )
                .is_none(),
            "duplicate case ID"
        );
    }
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({"research_only":true,"formal_qualification":false,"action_authorized":false,"pins_sha256":sha(&pins_raw),"requests_sha256":sha(&requests_raw),"candidate_sha256":model_raw.as_ref().map(|x|sha(x)),"source_snapshot":option_env!("ALR_SOURCE_SNAPSHOT"),"outcomes":outcomes}),
    )?;
    Ok(())
}
