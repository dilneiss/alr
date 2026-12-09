//! Offline bridge from learned source proposals to the native proof engine.
use alr_models::decisions::{replay_relation_proposal, RelationProposal};
use std::io::{self, BufRead, Read, Write};

fn main() -> anyhow::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    loop {
        let mut line = String::new();
        let n = (&mut input).take(2_000_001).read_line(&mut line)?;
        if n == 0 {
            break;
        }
        anyhow::ensure!(n <= 2_000_000, "proposal frame too large");
        let proposal: RelationProposal = serde_json::from_str(&line)?;
        serde_json::to_writer(&mut output, &replay_relation_proposal(&proposal))?;
        writeln!(output)?;
        output.flush()?;
    }
    Ok(())
}
