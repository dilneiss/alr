//! Read-only, development-only shadow evaluation of a frozen ordinal Score model.
//!
//! The executable never reads expected answers: only the existence of a labeled
//! question selects the inventory. A separate offline auditor joins predictions
//! to the already-frozen development baseline. No production route is changed.

use alr_cli::kit_jev::load_catalog;
use alr_cli::kit_split_v2::{partition_of, Partition};
use alr_models::dynamic_score::parse_rubric;
use alr_models::jev_playground::{JevQuestionInput, JevState, JevTypedJudgeEngine};
use alr_models::semantic_compiler::SemanticCompilerModel;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn sha256(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}

/// Prefer an explicitly delimited submission, then a top-level text field.
/// Never turn question instructions or structured reference context into input.
fn score_target(state: &JevState, question: &JevQuestionInput) -> (String, &'static str) {
    if let Some(instructions) = question.instructions.as_deref() {
        let mut remaining = instructions;
        let mut targets = Vec::new();
        while let Some(start) = remaining.find('«') {
            let after = &remaining[start + '«'.len_utf8()..];
            let Some(end) = after.find('»') else {
                break;
            };
            let target = after[..end].trim();
            if !target.is_empty() {
                targets.push(target);
            }
            remaining = &after[end + '»'.len_utf8()..];
        }
        if !targets.is_empty() {
            return (targets.join(" "), "delimited_target");
        }
    }
    if let JevState::Objeto(Value::Object(fields)) = state {
        for key in [
            "texto",
            "mensagem",
            "prompt",
            "conteudo",
            "comentario",
            "resposta",
        ] {
            if let Some(text) = fields.get(key).and_then(Value::as_str) {
                if !text.trim().is_empty() {
                    return (text.to_string(), "submitted_text");
                }
            }
        }
        // An unknown envelope cannot be treated as proof of its contents.
        // The specialist will abstain rather than score the reference context.
        return (String::new(), "unsupported_envelope");
    }
    (state.as_text(), "plain_text")
}

fn run(model_path: PathBuf, output_path: PathBuf) -> Result<()> {
    if output_path.exists() {
        bail!("refusing to overwrite an existing research artifact");
    }
    let model_raw = std::fs::read(&model_path).context("cannot read semantic artifact")?;
    let model = SemanticCompilerModel::from_bytes(&model_raw)
        .context("semantic artifact integrity or schema validation failed")?;
    if model.spec.v94.is_none() && model.spec.v95.is_none() {
        bail!("semantic artifact has no V9.4/V9.5 Score specialist");
    }
    let (catalog_raw, _) =
        alr_cli::kit_split::load_catalog_bytes().map_err(|error| anyhow::anyhow!(error))?;
    let catalog = load_catalog().map_err(|error| anyhow::anyhow!(error))?;
    let engine = JevTypedJudgeEngine::new();
    let mut rows = Vec::new();
    let mut occurrences: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut apps = 0usize;

    for app in &catalog.apps {
        if !app.modelo || partition_of(&app.id) != Partition::Dev {
            continue;
        }
        apps += 1;
        for case in &app.casos {
            let mut question_ids: Vec<_> = case.request.questions.keys().collect();
            question_ids.sort();
            for question_id in question_ids {
                let question = &case.request.questions[question_id];
                if question.r#type != "score" || !case.esperado.contains_key(question_id) {
                    continue;
                }
                let criteria = question
                    .criteria
                    .as_ref()
                    .context("labeled Score question without a rubric")?;
                let rubric = parse_rubric(criteria).context("invalid Score rubric")?;
                let key = (app.id.clone(), question_id.clone());
                let occurrence = occurrences.entry(key).or_insert(0);
                let (target, target_source) = score_target(&case.request.state, question);
                let outcome = engine.evaluate_dynamic_score_with_representation(
                    &target,
                    question,
                    Some(&model),
                )?;
                // Explicit abstentions do not silently become midpoint predictions.
                rows.push(json!({
                    "app": app.id,
                    "question": question_id,
                    "occurrence": *occurrence,
                    "target_source": target_source,
                    "target_sha256": sha256(target.as_bytes()),
                    "rubric_id": rubric.rubric_digest(),
                    "levels": rubric.levels.len(),
                    "predicted": if outcome.abstained { None } else { Some(outcome.score) },
                    "abstained": outcome.abstained,
                    "confidence": if outcome.abstained { 0.0 } else { outcome.confidence },
                    "probabilities": outcome.probabilities,
                    "reason": outcome.reason,
                    "support_count": outcome.supporting_evidence.len(),
                    "contradiction_count": outcome.contradicting_evidence.len(),
                }));
                *occurrence += 1;
            }
        }
    }
    if rows.is_empty() {
        bail!("no labeled Score questions in development inventory");
    }
    let report = json!({
        "schema": 1,
        "purpose": "development_only_shadow_not_promoted",
        "partition": "dev",
        "catalog_sha256": sha256(&catalog_raw),
        "model_sha256": sha256(&model_raw),
        "model_path": model_path.to_string_lossy().replace('\\', "/"),
        "specialist": if model.spec.v95.is_some() { "v95" } else { "v94" },
        "apps": apps,
        "score_checks": rows.len(),
        "rows": rows,
    });
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&output_path, serde_json::to_vec_pretty(&report)?)?;
    println!(
        "saved {} Score shadow predictions to {}",
        rows.len(),
        output_path.display()
    );
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut model = None;
    let mut output = None;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--model" => model = Some(PathBuf::from(args.next().context("missing --model value")?)),
            "--out" => output = Some(PathBuf::from(args.next().context("missing --out value")?)),
            // No alternate partition can be requested, even with an opt-in env var.
            _ => bail!("unexpected argument: {flag}; this runner is dev-only"),
        }
    }
    run(
        model.context("--model is required")?,
        output.context("--out is required")?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(instructions: Option<&str>) -> JevQuestionInput {
        JevQuestionInput {
            r#type: "score".to_string(),
            instructions: instructions.map(str::to_string),
            proposition: None,
            criteria: None,
            threshold: None,
        }
    }

    #[test]
    fn explicit_submission_outweighs_background_context() {
        let state = JevState::Objeto(json!({
            "contexto": {"exemplo": "excellent role with examples"},
            "texto": "write a post"
        }));
        assert_eq!(
            score_target(&state, &question(None)),
            ("write a post".into(), "submitted_text")
        );
    }

    #[test]
    fn quoted_target_outweighs_state_and_reference_examples() {
        let state = JevState::Texto("unrelated policy".into());
        let selected = score_target(
            &state,
            &question(Some("Example «the actual item»; rubric excellent")),
        );
        assert_eq!(selected, ("the actual item".into(), "delimited_target"));
    }

    #[test]
    fn unknown_envelopes_fail_closed() {
        let state = JevState::Objeto(json!({"contexto": {"nivel": 3}}));
        assert_eq!(
            score_target(&state, &question(None)),
            (String::new(), "unsupported_envelope")
        );
    }
}
