//! Offline state learning and paired extraction evaluation.
use alr_models::{
    research_information_state::{InformationStateModel, StateExample},
    research_text_facts::{Example, Extractor, SemanticExtractor},
    research_typed_facts::TypedFactCase,
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::Result;
use serde_json::json;
use sha2::{Digest, Sha256};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(args.len()==6,"expected model, exact training, state training, state training SHA-256, state holdout, extraction cases");
    let read = |i: usize, limit: u64| -> Result<Vec<u8>> {
        anyhow::ensure!(
            std::fs::metadata(&args[i])?.len() <= limit,
            "input too large"
        );
        Ok(std::fs::read(&args[i])?)
    };
    let sha = |b: &[u8]| hex::encode(Sha256::digest(b));
    let artifact = read(0, 64 * 1024 * 1024)?;
    let model = SemanticCompilerModel::from_bytes(&artifact)?;
    let exact_raw = read(1, 1024 * 1024)?;
    let exact = Extractor::learn(&serde_json::from_slice::<Vec<Example>>(&exact_raw)?)?;
    let raw = read(2, 2 * 1024 * 1024)?;
    anyhow::ensure!(sha(&raw) == args[3], "state training digest mismatch");
    let training: Vec<StateExample> = serde_json::from_slice(&raw)?;
    let state = InformationStateModel::learn(&model, &training)?;
    let held_raw = read(4, 2 * 1024 * 1024)?;
    let held: Vec<StateExample> = serde_json::from_slice(&held_raw)?;
    anyhow::ensure!((1..=4096).contains(&held.len()), "invalid holdout size");
    let scores = |rows: &[StateExample]| {
        rows.iter()
            .map(|x| state.predict(&model, &x.context))
            .collect::<Result<Vec<_>>>()
    };
    let cases_raw = read(5, 8 * 1024 * 1024)?;
    let cases: Vec<TypedFactCase> = serde_json::from_slice(&cases_raw)?;
    anyhow::ensure!((1..=512).contains(&cases.len()), "invalid batch size");
    let hybrid = SemanticExtractor::learn(&exact, &model)?;
    let baseline = cases
        .iter()
        .map(|c| hybrid.evaluate(c))
        .collect::<Result<Vec<_>>>()?;
    let guarded = cases
        .iter()
        .map(|c| hybrid.evaluate_information_state(c, &state))
        .collect::<Result<Vec<_>>>()?;
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({"candidate_sha256":sha(&artifact),"exact_training_sha256":sha(&exact_raw),"state_training_sha256":sha(&raw),"state_holdout_sha256":sha(&held_raw),"request_sha256":sha(&cases_raw),"train_scores":scores(&training)?,"holdout_scores":scores(&held)?,"baseline":baseline,"guarded":guarded,"research_only":true,"formal_qualification":false,"action_authorized":false}),
    )?;
    Ok(())
}
