//! C62 offline feature extraction. No labels, fitting or serving authority.
use alr_models::{decisions::check_json_depth, semantic_compiler::SemanticCompilerModel};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    id: String,
    premise: String,
    hypothesis: String,
}

#[derive(Serialize)]
struct Observation {
    id: String,
    baseline: Option<[f64; 3]>,
    features: Option<Vec<f32>>,
    excluded: Option<&'static str>,
}

fn sha(raw: &[u8]) -> String {
    hex::encode(Sha256::digest(raw))
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(args.len() == 2, "expected model and pair inventory");
    ensure!(
        std::fs::metadata(&args[1])?.len() <= 8 * 1024 * 1024,
        "inventory too large"
    );
    let raw = std::fs::read(&args[1])?;
    check_json_depth(&serde_json::from_slice(&raw)?, 8)?;
    let rows: Vec<Pair> = serde_json::from_slice(&raw)?;
    ensure!((1..=4096).contains(&rows.len()), "invalid pair count");
    let artifact = std::fs::read(&args[0])?;
    let model = SemanticCompilerModel::from_bytes(&artifact)?;
    let spec = model
        .spec
        .v95
        .as_ref()
        .context("semantic representation missing")?;
    let ext = spec
        .v96
        .as_ref()
        .context("centered representation missing")?;
    let budget = spec.max_seq_len.saturating_sub(2);
    let mut ids = BTreeSet::new();
    let mut observations = Vec::with_capacity(rows.len());
    for row in rows {
        ensure!(
            !row.id.is_empty() && row.id.len() <= 128 && ids.insert(row.id.clone()),
            "invalid or duplicate ID"
        );
        let too_long = [&row.premise, &row.hypothesis]
            .iter()
            .any(|t| t.len() > 512 || spec.tokenize_raw_pieces(t).len() > budget);
        if too_long || row.premise.trim().is_empty() || row.hypothesis.trim().is_empty() {
            observations.push(Observation {
                id: row.id,
                baseline: None,
                features: None,
                excluded: Some("empty_or_over_budget"),
            });
            continue;
        }
        let p = spec.encode_text_cached(&model, &row.premise);
        let h = spec.encode_text_cached(&model, &row.hypothesis);
        let forward = spec.factual_relation_probs(&p, &h);
        let reverse = spec.factual_relation_probs(&h, &p);
        let (ph, hp) = spec.maxsim_pair(&p, &h);
        let mut features = vec![
            ext.centered_cosine(&p.sent_vec, &h.sent_vec) as f32,
            ph as f32,
            hp as f32,
        ];
        features.extend(forward.iter().chain(&reverse).map(|v| *v as f32));
        // Full frozen sentence interactions rather than a handful of logits.
        // The direction is retained for asymmetric entailment.
        for (&a, &b) in p.sent_vec.iter().zip(&h.sent_vec) {
            features.extend([a, b, a * b, a - b, (a - b).abs()]);
        }
        ensure!(
            features.iter().all(|v| v.is_finite())
                && forward
                    .iter()
                    .all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0),
            "invalid feature or probability"
        );
        observations.push(Observation {
            id: row.id,
            baseline: Some(forward),
            features: Some(features),
            excluded: None,
        });
    }
    serde_json::to_writer(
        std::io::stdout().lock(),
        &serde_json::json!({
            "research_only": true, "formal_qualification": false, "action_authorized": false,
            "source_snapshot": option_env!("ALR_SOURCE_SNAPSHOT"), "candidate_sha256": sha(&artifact), "inventory_sha256": sha(&raw),
            "feature_schema": "c62-directed-sentence-interaction-v1", "label_order": ["entailment", "neutral", "contradiction"], "rows": observations
        }),
    )?;
    Ok(())
}
