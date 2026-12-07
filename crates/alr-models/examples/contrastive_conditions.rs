//! Paired offline text-shadow evaluation. No decision authorization.
use alr_models::{
    decisions::check_json_depth,
    research_conditions::{
        evaluate_contrastive_conditions, evaluate_scoped_conditions,
        evaluate_scoped_conditions_with_model, PremiseContrast, ScopedConditionCase,
    },
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    request: ScopedConditionCase,
    contrasts: Vec<PremiseContrast>,
}

fn sha(raw: &[u8]) -> String {
    hex::encode(Sha256::digest(raw))
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(args.len() == 2, "expected batch and frozen model");
    ensure!(
        std::fs::metadata(&args[0])?.len() <= 16 * 1024 * 1024,
        "batch too large"
    );
    let raw = std::fs::read(&args[0])?;
    check_json_depth(&serde_json::from_slice(&raw)?, 32)?;
    let cases: Vec<Case> = serde_json::from_slice(&raw)?;
    ensure!((1..=1024).contains(&cases.len()), "invalid batch size");
    let artifact = std::fs::read(&args[1])?;
    let model = SemanticCompilerModel::from_bytes(&artifact)?;
    let mut outcomes = BTreeMap::new();
    for c in cases {
        ensure!(!c.id.is_empty() && c.id.len() <= 128, "invalid case ID");
        for r in &c.request.evidence {
            ensure!(
                r.sha256.as_deref() == Some(sha(r.excerpt.as_bytes()).as_str()),
                "record digest mismatch"
            );
        }
        let lexical = evaluate_scoped_conditions(&c.request)?;
        let hybrid = evaluate_scoped_conditions_with_model(&c.request, &model)?;
        let contrast_lexical = evaluate_contrastive_conditions(&c.request, &c.contrasts, None)?;
        let contrast_hybrid =
            evaluate_contrastive_conditions(&c.request, &c.contrasts, Some(&model))?;
        ensure!(outcomes.insert(c.id,json!({"lexical":lexical,"hybrid":hybrid,"contrast_lexical":contrast_lexical,"contrast_hybrid":contrast_hybrid})).is_none(),"duplicate case ID");
    }
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({"research_only":true,"formal_qualification":false,"action_authorized":false,"request_sha256":sha(&raw),"candidate_sha256":sha(&artifact),"source_snapshot":option_env!("ALR_SOURCE_SNAPSHOT"),"outcomes":outcomes}),
    )?;
    Ok(())
}
