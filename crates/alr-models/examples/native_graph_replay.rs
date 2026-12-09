use alr_models::research_native_graph::NativeGraph;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::io::{self, BufRead, Write};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    tokens: Vec<String>,
    language: usize,
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(args.len() == 2, "expected weights and SHA-256");
    let graph = NativeGraph::load(&std::fs::read(&args[0])?, &args[1])?;
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let row: Input = serde_json::from_str(&line.context("input")?)?;
        serde_json::to_writer(&mut out, &graph.analyze_tokens(&row.tokens, row.language)?)?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}
