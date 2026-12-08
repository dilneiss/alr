//! Development-only layer comparison. Gold selects diagnostic pairs, never inference.
use alr_models::{
    decisions::{attribute_record, evaluate_decisions, DecisionsEvalContext, DecisionsRequest},
    noul_v93::{evaluate_noul_open_world_scoped, NoulCalibrationProfile},
    semantic_compiler::SemanticCompilerModel,
    semantic_v95::predict_noul_relations_v95,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct Scenario {
    id: String,
    family: String,
    request: DecisionsRequest,
    gold: BTreeMap<String, Gold>,
}

#[derive(Deserialize)]
struct Gold {
    gold_answer: Value,
    gold_polarity: BTreeMap<String, String>,
    decisive_evidence: Vec<String>,
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let all_pairs = args.get(2).is_some_and(|arg| arg == "--all-pairs");
    ensure!(
        args.len() == 2 || (args.len() == 3 && all_pairs),
        "expected diagnostic inventory and candidate artifact [--all-pairs]"
    );
    let inventory = std::fs::read(&args[0])?;
    let raw = std::fs::read(&args[1])?;
    let model = SemanticCompilerModel::from_bytes(&raw)?;
    let v95 = model
        .spec
        .v95
        .as_ref()
        .context("missing V95 relation head")?;
    let profile = NoulCalibrationProfile {
        accept_entail_threshold: v95.noul_cal.entail_threshold,
        accept_contradict_threshold: v95.noul_cal.contradict_threshold,
        conflict_threshold: 0.25,
        min_margin: v95.noul_cal.min_margin,
    };
    let ctx = DecisionsEvalContext {
        semantic_model: Some(&model),
        ..Default::default()
    };
    let scenarios: Vec<Scenario> = serde_json::from_slice(&inventory)?;
    ensure!(!scenarios.is_empty(), "empty diagnostic inventory");
    let mut seen = BTreeSet::new();
    let mut questions = Vec::new();
    let mut pairs = Vec::new();
    for mut scenario in scenarios {
        ensure!(seen.insert(scenario.id.clone()), "duplicate scenario");
        // Only Noul requests are needed; preserve evidence, subject, time and profile.
        scenario
            .request
            .questions
            .retain(|_, q| q.proposition.is_some());
        ensure!(
            !scenario.request.questions.is_empty(),
            "no factual questions"
        );
        let response = evaluate_decisions(&scenario.request, &ctx)?;
        for (qid, question) in &scenario.request.questions {
            let claim = question
                .proposition
                .as_deref()
                .context("missing proposition")?;
            let gold = scenario.gold.get(qid).context("missing gold")?;
            let answer = response.answers.get(qid).context("missing answer")?;
            ensure!(!answer.action_authorized, "unexpected authorization");
            let expected = match &gold.gold_answer {
                Value::Bool(true) => "TRUE",
                Value::Bool(false) => "FALSE",
                Value::String(s) if s == "UNKNOWN" => "UNKNOWN",
                _ => anyhow::bail!("unsupported gold answer"),
            };
            questions.push(json!({"scenario_id":scenario.id,"family":scenario.family,"question_id":qid,"gold":expected,"state":answer.state,"reason":answer.reasoning,"strategy":answer.decision_strategy,"citations":answer.citations,"contradicting_citations":answer.contradicting_citations}));
            for record in &scenario.request.evidence {
                let label = gold
                    .gold_polarity
                    .get(&record.id)
                    .context("missing polarity label")?;
                let decisive = gold.decisive_evidence.contains(&record.id);
                let (attributed, coverage) = attribute_record(&record.excerpt, claim);
                // Raw pair diagnostics deliberately bypass selection, cleaning and the
                // final decision guard. By default only gold decisive pairs
                // incur neural work; opt in to measure contextual false positives.
                let layers = if decisive || all_pairs {
                    let probs = predict_noul_relations_v95(&model, &[&record.excerpt], claim)[0];
                    ensure!(probs.iter().all(|p| p.is_finite()), "nonfinite relation");
                    let relation = ["supporting", "contradicting", "contextual"][(0..3)
                        .max_by(|&a, &b| probs[a].total_cmp(&probs[b]))
                        .unwrap()];
                    let out = evaluate_noul_open_world_scoped(
                        &record.excerpt,
                        claim,
                        Some(&model),
                        Some(&profile),
                        None,
                    );
                    ensure!(!out.action_authorized, "unexpected pair authorization");
                    json!({"raw_relation":relation,"raw_probs_entail_contradict_neutral":probs,"scoped_state":out.state,"scoped_reason":out.reason,"used_neural_encoder":out.used_neural_encoder})
                } else {
                    Value::Null
                };
                pairs.push(json!({"scenario_id":scenario.id,"family":scenario.family,"question_id":qid,"evidence_id":record.id,"gold_polarity":label,"decisive":decisive,"attributed":attributed,"coverage":coverage,"layers":layers}));
            }
        }
    }
    serde_json::to_writer_pretty(
        std::io::stdout().lock(),
        &json!({"development_only":true,"formal_qualification":false,"inventory_sha256":hex::encode(Sha256::digest(&inventory)),"candidate_sha256":hex::encode(Sha256::digest(&raw)),"questions":questions,"pairs":pairs}),
    )?;
    Ok(())
}
