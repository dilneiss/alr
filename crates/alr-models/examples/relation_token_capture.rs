//! Research capture of directional token representations, without labels or
//! model activation. Preserve token order and individual token coordinates.
use alr_models::semantic_compiler::SemanticCompilerModel;
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
struct Pair {
    premise: String,
    claim: String,
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(args.len() == 2, "expected artifact and pair inventory");
    let artifact = std::fs::read(&args[0])?;
    let input = std::fs::read(&args[1])?;
    let model = SemanticCompilerModel::from_bytes(&artifact)?;
    let spec = model.spec.v95.as_ref().context("missing v95 branch")?;
    let pairs: Vec<Pair> = serde_json::from_slice(&input)?;
    ensure!(
        !pairs.is_empty() && pairs.len() <= 512,
        "invalid capture batch"
    );
    let encode = |text: &str| {
        let v = spec.encode_text_cached(&model, text);
        let ids = spec.tokenize_raw_pieces(text);
        let truncated = ids.len() > spec.max_seq_len.saturating_sub(2);
        let count = v.token_count;
        // Keep the native factual channel and the complementary retrieval
        // representation separate; do not collapse into blockwise summaries.
        let factual = if v.factual_xa_vecs.len() == count * spec.cross_dim {
            &v.factual_xa_vecs
        } else {
            &v.xa_vecs
        };
        let tokens: Vec<Vec<f32>> = v
            .tok_vecs
            .chunks_exact(spec.tok_dim)
            .zip(factual.chunks_exact(spec.cross_dim))
            .map(|(a, b)| a.iter().chain(b).copied().collect())
            .collect();
        (v, tokens, truncated)
    };
    let mut out = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let (a, av, at) = encode(&pair.premise);
        let (b, bv, bt) = encode(&pair.claim);
        ensure!(
            av.len() == a.token_count && bv.len() == b.token_count,
            "token shape mismatch"
        );
        ensure!(
            av.iter().chain(&bv).flatten().all(|x| x.is_finite()),
            "nonfinite token vector"
        );
        let base = spec.factual_relation_probs(&a, &b);
        let (ab, ba) = spec.maxsim_pair(&a, &b);
        out.push(serde_json::json!({"premise":av,"claim":bv,"base":base,"retrieval":[ab,ba],"truncated":at||bt}));
    }
    serde_json::to_writer(
        std::io::stdout().lock(),
        &serde_json::json!({
            "artifact_sha256":hex::encode(Sha256::digest(&artifact)),
            "input_sha256":hex::encode(Sha256::digest(&input)),
            "token_dim":spec.tok_dim+spec.cross_dim,
            "rows":out,
        }),
    )?;
    Ok(())
}
