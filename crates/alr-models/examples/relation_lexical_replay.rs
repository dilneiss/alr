//! Native research replay from scoped normalized text.
use alr_models::research_quantized_head::QuantizedHead;
use alr_models::research_relation_features::{
    normalize_relation_text, SelectivePolicy, StructuralScaler, STRUCTURAL_DIM,
};
use alr_models::research_relation_lexical::LexicalFeatures;
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, Read, Write};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    scaler: StructuralScaler,
    policy: SelectivePolicy,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    premise: String,
    hypothesis: String,
}

fn digest(s: &str) -> anyhow::Result<[u8; 32]> {
    hex::decode(s)?
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid digest length"))
}

fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    anyhow::ensure!(
        args.len() == 9 || (args.len() == 10 && args[9] == "--raw"),
        "usage: relation_lexical_replay STRUCTURAL SHA LEXICAL SHA VOCAB SHA CONFIG SHA [--raw]"
    );
    let structural = QuantizedHead::load(std::fs::File::open(&args[1])?, digest(&args[2])?)?;
    let lexical = QuantizedHead::load(std::fs::File::open(&args[3])?, digest(&args[4])?)?;
    let vocab = LexicalFeatures::load(std::fs::File::open(&args[5])?, digest(&args[6])?)?;
    anyhow::ensure!(
        structural.coefficient_count() == STRUCTURAL_DIM
            && lexical.coefficient_count() == vocab.coefficient_count(),
        "head dimension mismatch"
    );
    let mut raw = Vec::new();
    std::fs::File::open(&args[7])?
        .take(65537)
        .read_to_end(&mut raw)?;
    anyhow::ensure!(
        raw.len() <= 65536 && <[u8; 32]>::from(Sha256::digest(&raw)) == digest(&args[8])?,
        "invalid config snapshot"
    );
    let config: Config = serde_json::from_slice(&raw)?;
    let mut input = io::stdin().lock();
    let mut output = io::BufWriter::new(io::stdout().lock());
    let mut line = String::new();
    loop {
        line.clear();
        let n = (&mut input).take(262145).read_line(&mut line)?;
        if n == 0 {
            break;
        }
        anyhow::ensure!(n <= 262144, "oversized row");
        let mut row: Row = serde_json::from_str(&line)?;
        if args.len() == 10 {
            row.premise = normalize_relation_text(&row.premise)?;
            row.hypothesis = normalize_relation_text(&row.hypothesis)?;
        }
        let (s, l) = vocab.features(&row.premise, &row.hypothesis, &config.scaler)?;
        let p = structural.probability(&s)?;
        let q = lexical.probability(&l)?;
        let decision = config.policy.decide(p, q)?;
        serde_json::to_writer(
            &mut output,
            &serde_json::json!({"premise_normalized":row.premise,"hypothesis_normalized":row.hypothesis,"features":l,"structural_probability":p,"lexical_probability":q,"decision":decision}),
        )?;
        writeln!(output)?;
    }
    output.flush()?;
    Ok(())
}
