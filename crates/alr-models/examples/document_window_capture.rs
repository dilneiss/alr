//! Label-free capture of full-document window representations for contrastive
//! retrieval experiments. Native token and sentence representations remain
//! frozen; exact source offsets survive capture.
use alr_models::{
    document_windows::DocumentIndex, semantic_compiler::SemanticCompilerModel, simd::dot_f32,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
struct Input {
    document: String,
    claim: String,
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(args.len() == 2, "expected model and label-free inventory");
    let artifact = std::fs::read(&args[0])?;
    let input = std::fs::read(&args[1])?;
    let model = SemanticCompilerModel::from_bytes(&artifact)?;
    let spec = model.spec.v95.as_ref().context("missing encoder")?;
    let pairs: Vec<Input> = serde_json::from_slice(&input)?;
    ensure!(!pairs.is_empty() && pairs.len() <= 64, "invalid batch size");
    let mut results = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let claim = spec.encode_text_cached(&model, &pair.claim);
        let doc = DocumentIndex::encode(&model, spec, None, &pair.document);
        let windows:Vec<_>=doc.windows.iter().map(|w| {
            let cos=f64::from(dot_f32(&w.encoded.sent_vec,&claim.sent_vec));
            let (ab,ba)=spec.maxsim_pair(&w.encoded,&claim);
            let relation=spec.factual_relation_probs(&w.encoded,&claim);
            serde_json::json!({"start":w.range.start,"end":w.range.end,"vector":w.encoded.sent_vec.as_slice(),"base":[cos,ab,ba],"relation":relation})
        }).collect();
        results.push(serde_json::json!({"complete":doc.complete,"claim_vector":claim.sent_vec.as_slice(),"claim_truncated":spec.tokenize_raw_pieces(&pair.claim).len()>spec.max_seq_len.saturating_sub(2),"windows":windows}));
    }
    serde_json::to_writer(
        std::io::stdout().lock(),
        &serde_json::json!({"model_sha256":hex::encode(Sha256::digest(&artifact)),"inventory_sha256":hex::encode(Sha256::digest(&input)),"rows":results}),
    )?;
    Ok(())
}
