//! Research-only scoring of precomputed sparse features from standard input.
use alr_models::research_quantized_head::QuantizedHead;
use std::io::{self, BufRead, Read, Write};

fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    anyhow::ensure!(args.len() == 3, "usage: quantized_head_replay HEAD SHA256");
    let digest: [u8; 32] = hex::decode(&args[2])?
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid digest length"))?;
    let head = QuantizedHead::load(std::fs::File::open(&args[1])?, digest)?;
    let mut output = io::BufWriter::new(io::stdout().lock());
    let mut input = io::stdin().lock();
    let mut line = String::new();
    loop {
        line.clear();
        let count = (&mut input)
            .take(16 * 1024 * 1024 + 1)
            .read_line(&mut line)?;
        if count == 0 {
            break;
        }
        anyhow::ensure!(count <= 16 * 1024 * 1024, "feature record too large");
        let features: Vec<(usize, f64)> = serde_json::from_str(&line)?;
        writeln!(output, "{}", head.probability(&features)?)?;
    }
    output.flush()?;
    Ok(())
}
