//! Offline diagnostic for comparing record attribution and relation inference.
//! Usage: cargo run -p alr-models --example noul_record_probe -- <request.json> <question_id> [model.alrsr1]
//! This deliberately bypasses serving and is not an authorization or promotion path.
use alr_models::decisions::{attribute_record, DecisionsRequest};
use alr_models::noul_evidence::analyze;
use alr_models::noul_v93::{evaluate_noul_v93, NoulCalibrationProfile};
use alr_models::semantic_compiler::SemanticCompilerModel;
use anyhow::{anyhow, Context, Result};
use serde_json::json;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !(2..=3).contains(&args.len()) {
        anyhow::bail!("expected request path, question ID, and optional model artifact");
    }
    let request: DecisionsRequest = serde_json::from_slice(&std::fs::read(&args[0])?)?;
    let question = request
        .questions
        .get(&args[1])
        .context("unknown question ID")?;
    let proposition = question
        .proposition
        .as_deref()
        .ok_or_else(|| anyhow!("question must supply a proposition"))?;
    let model = args
        .get(2)
        .map(|path| -> Result<_> { SemanticCompilerModel::from_bytes(&std::fs::read(path)?) })
        .transpose()?;
    let profile =
        model
            .as_ref()
            .and_then(|m| m.spec.v95.as_ref())
            .map(|v| NoulCalibrationProfile {
                accept_entail_threshold: v.noul_cal.entail_threshold,
                accept_contradict_threshold: v.noul_cal.contradict_threshold,
                conflict_threshold: 0.25,
                min_margin: v.noul_cal.min_margin,
            });
    let mut records = Vec::with_capacity(request.evidence.len());
    for record in &request.evidence {
        let (polarity, coverage) = attribute_record(&record.excerpt, proposition);
        let structural = evaluate_noul_v93(
            &record.excerpt,
            proposition,
            None,
            Some(&NoulCalibrationProfile::conservative()),
        );
        let semantic = model
            .as_ref()
            .map(|m| evaluate_noul_v93(&record.excerpt, proposition, Some(m), profile.as_ref()));
        records.push(json!({"id": record.id, "polarity": polarity, "coverage": coverage,
            "typed_evidence": analyze(&record.excerpt, proposition), "structural": structural, "semantic": semantic}));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"question_id": args[1], "records": records, "development_only": true, "action_authorized": false})
        )?
    );
    Ok(())
}
