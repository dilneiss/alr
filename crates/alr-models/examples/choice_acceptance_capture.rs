//! Development-only capture of the actual Rust Choice acceptance features.
use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v95::{
    set_capture_v96_accept_features, take_v96_accept_features, take_v96_candidates,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashSet;

#[derive(Deserialize)]
struct Group {
    id: String,
    query: String,
    candidates: Vec<String>,
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        args.len() == 2,
        "expected artifact and development inventory"
    );
    let raw = std::fs::read(&args[0])?;
    let input = std::fs::read(&args[1])?;
    let groups: Vec<Group> = serde_json::from_slice(&input)?;
    ensure!(!groups.is_empty(), "empty inventory");
    let model = SemanticCompilerModel::from_bytes(&raw)?;
    set_capture_v96_accept_features(true);
    let mut ids = HashSet::new();
    let mut rows = Vec::with_capacity(groups.len());
    for group in groups {
        ensure!(ids.insert(group.id.clone()), "duplicate group ID");
        ensure!(group.candidates.len() >= 2, "invalid pool");
        let candidates: Vec<_> = group
            .candidates
            .into_iter()
            .enumerate()
            .map(|(i, text)| (format!("{i:08}"), text))
            .collect();
        let outcome = model.decide(&group.query, &candidates);
        let features = take_v96_accept_features().context("missing acceptance capture")?;
        let captured = take_v96_candidates().context("missing candidate capture")?;
        ensure!(
            captured.len() == candidates.len(),
            "candidate count mismatch"
        );
        let pairs: Vec<_> = captured
            .iter()
            .map(|c| {
                json!({
                    "label": c.label, "cc": c.cos_centered, "cos": c.cos384,
                    "mq": c.ms_q2c, "mc": c.ms_c2q, "cross": c.cross_logit,
                    "app": c.pair_app_logit, "ent": c.nli_ent, "con": c.nli_con,
                    "neg": c.cmd_neg_conflict, "final": c.final_logit, "reranked": c.reranked,
                    "applicability_features": c.applicability_features
                })
            })
            .collect();
        let evidence = outcome
            .decision_evidence
            .context("missing decision evidence")?;
        rows.push(json!({"id": group.id, "features": features, "pairs": pairs,
            "winner": outcome.ranking.first().context("empty ranking")?.label,
            "accepted": !outcome.abstained, "ambiguous": outcome.ambiguous,
            "p_accept": evidence.applicability_prob.context("missing applicability")?}));
    }
    set_capture_v96_accept_features(false);
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({
            "artifact_sha256": format!("{:x}", Sha256::digest(&raw)),
            "inventory_sha256": format!("{:x}", Sha256::digest(&input)),
            "source_snapshot": option_env!("ALR_SOURCE_SNAPSHOT"), "rows": rows
        }),
    )?;
    Ok(())
}
