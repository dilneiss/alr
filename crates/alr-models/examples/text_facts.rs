//! Offline extraction training and evaluation with separate pinned input bytes.
use alr_models::{
    research_fact_alignment::{AlignmentGuard, ContrastExample, GuardMode},
    research_text_facts::{Example, Extractor, SemanticExtractor},
    research_typed_facts::TypedFactCase,
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::Result;
use serde_json::json;
use sha2::{Digest, Sha256};

fn main() -> Result<()> {
    let a: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        matches!(a.len(),3|4|7|8),
        "expected training path, SHA-256, cases, optional model and optional contrast training path, SHA-256, holdout path, guard mode"
    );
    anyhow::ensure!(
        std::fs::metadata(&a[0])?.len() <= 1024 * 1024
            && std::fs::metadata(&a[2])?.len() <= 8 * 1024 * 1024,
        "input too large"
    );
    let training = std::fs::read(&a[0])?;
    anyhow::ensure!(
        hex::encode(Sha256::digest(&training)) == a[1],
        "training digest mismatch"
    );
    let examples: Vec<Example> = serde_json::from_slice(&training)?;
    let extractor = Extractor::learn(&examples)?;
    let artifact = a.get(3).map(std::fs::read).transpose()?;
    let model = artifact
        .as_deref()
        .map(SemanticCompilerModel::from_bytes)
        .transpose()?;
    let hybrid = model
        .as_ref()
        .map(|m| SemanticExtractor::learn(&extractor, m))
        .transpose()?;
    let mut contrast = serde_json::Value::Null;
    let mode_name = a.get(7).map(String::as_str).unwrap_or("both");
    let mode = match mode_name {
        "both" => GuardMode::Both,
        "alignment" => GuardMode::Alignment,
        "factuality" => GuardMode::Factuality,
        _ => anyhow::bail!("invalid guard mode"),
    };
    let guard = if a.len() >= 7 {
        anyhow::ensure!(
            std::fs::metadata(&a[4])?.len() <= 2 * 1024 * 1024
                && std::fs::metadata(&a[6])?.len() <= 2 * 1024 * 1024,
            "contrast inputs too large"
        );
        let tr = std::fs::read(&a[4])?;
        let held = std::fs::read(&a[6])?;
        anyhow::ensure!(
            hex::encode(Sha256::digest(&tr)) == a[5],
            "contrast training digest mismatch"
        );
        let train: Vec<ContrastExample> = serde_json::from_slice(&tr)?;
        let hold: Vec<ContrastExample> = serde_json::from_slice(&held)?;
        anyhow::ensure!(
            (1..=4096).contains(&hold.len()),
            "invalid contrast holdout size"
        );
        let m = model
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("contrast model missing"))?;
        let g = AlignmentGuard::learn(m, &train)?;
        let scores = |rows: &[ContrastExample]| {
            rows.iter()
                .map(|e| g.score(m, &e.prototype, &e.context))
                .collect::<Result<Vec<_>>>()
        };
        contrast = json!({"training_sha256":a[5],"holdout_sha256":hex::encode(Sha256::digest(&held)),"train_scores":scores(&train)?,"holdout_scores":scores(&hold)?});
        Some(g)
    } else {
        None
    };
    let raw = std::fs::read(&a[2])?;
    let cases: Vec<TypedFactCase> = serde_json::from_slice(&raw)?;
    anyhow::ensure!((1..=512).contains(&cases.len()), "invalid batch size");
    let outcomes = cases
        .iter()
        .map(|c| match (&hybrid, &guard) {
            (Some(x), Some(g)) => x.evaluate_guarded_mode(c, g, mode),
            (Some(x), None) => x.evaluate(c),
            (None, _) => extractor.evaluate(c),
        })
        .collect::<Result<Vec<_>>>()?;
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({"training_sha256":a[1],"request_sha256":hex::encode(Sha256::digest(&raw)),"candidate_sha256":artifact.as_ref().map(|b|hex::encode(Sha256::digest(b))),"contrast":contrast,"guard_mode":if guard.is_some(){mode_name}else{"none"},"patterns":extractor.pattern_count(),"research_only":true,"formal_qualification":false,"action_authorized":false,"outcomes":outcomes}),
    )?;
    Ok(())
}
