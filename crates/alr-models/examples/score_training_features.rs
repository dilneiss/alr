//! Offline training feature extraction from the exact CPU inference path.
//! Input contains only registered training rubric groups; no serving activation.
use alr_models::{
    quantity::score_rubric_quantitative_alignment, semantic_compiler::SemanticCompilerModel,
};
use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Deserialize)]
struct Group {
    text: String,
    levels: Vec<String>,
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        args.len() == 2,
        "expected artifact and training groups JSON"
    );
    let model = SemanticCompilerModel::from_bytes(&std::fs::read(&args[0])?)?;
    let spec = model.spec.v95.as_ref().context("missing semantic branch")?;
    let groups: Vec<Group> = serde_json::from_slice(&std::fs::read(&args[1])?)?;
    let mut output = Vec::with_capacity(groups.len());
    for group in groups {
        let q = spec.encode_text_cached(&model, &group.text);
        let mut features = Vec::with_capacity(group.levels.len());
        for level in group.levels {
            let lv = spec.encode_text_cached(&model, &level);
            let cos = q
                .sent_vec
                .iter()
                .zip(lv.sent_vec.iter())
                .map(|(a, b)| a * b)
                .sum::<f32>() as f64;
            let (q2l, l2q) = spec.maxsim_pair(&q, &lv);
            let (nli, score) = spec.cross_attend_pair_noul_only(&q, &lv);
            let (qm, qmm) = score_rubric_quantitative_alignment(&group.text, &level);
            let row = [cos, q2l, l2q, score, nli[0] - nli[2], qm, qmm];
            anyhow::ensure!(row.iter().all(|v| v.is_finite()), "non-finite feature");
            features.push(row);
        }
        output.push(features);
    }
    serde_json::to_writer(std::io::stdout().lock(), &output)?;
    Ok(())
}
