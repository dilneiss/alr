//! Research replay and single-threaded in-process benchmark.
use alr_models::research_relation_bundle::RelationBundle;
use std::io::{self, BufRead, Read, Write};
use std::time::Instant;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    premise: String,
    hypothesis: String,
}

fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    anyhow::ensure!(
        args.len() == 3 || (args.len() == 4 && args[3] == "--bench"),
        "usage: relation_bundle_replay BUNDLE SHA [--bench]"
    );
    let digest: [u8; 32] = hex::decode(&args[2])?
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid digest length"))?;
    let start = Instant::now();
    let model = RelationBundle::load(std::fs::File::open(&args[1])?, digest)?;
    let load_ns = start.elapsed().as_nanos();
    let mut input = io::stdin().lock();
    let mut output = io::BufWriter::new(io::stdout().lock());
    let mut line = String::new();
    let bench = args.len() == 4;
    let mut rows = Vec::new();
    let mut input_bytes = 0usize;
    loop {
        line.clear();
        let n = (&mut input).take(262145).read_line(&mut line)?;
        if n == 0 {
            break;
        }
        anyhow::ensure!(n <= 262144, "oversized row");
        let row: Row = serde_json::from_str(&line)?;
        if bench {
            input_bytes += n;
            anyhow::ensure!(
                rows.len() < 10000 && input_bytes <= 16 * 1024 * 1024,
                "benchmark inventory limit"
            );
            rows.push(row);
        } else {
            serde_json::to_writer(&mut output, &model.predict(&row.premise, &row.hypothesis)?)?;
            writeln!(output)?;
        }
    }
    if bench {
        anyhow::ensure!(!rows.is_empty(), "empty benchmark");
        for row in &rows {
            std::hint::black_box(model.predict(&row.premise, &row.hypothesis)?);
        }
        let mut timings = Vec::with_capacity(rows.len() * 10);
        let start = Instant::now();
        for _ in 0..10 {
            for row in &rows {
                let one = Instant::now();
                std::hint::black_box(model.predict(&row.premise, &row.hypothesis)?);
                timings.push(one.elapsed().as_nanos());
            }
        }
        let elapsed = start.elapsed().as_nanos();
        timings.sort_unstable();
        let quantile = |percent: usize| timings[(timings.len() * percent).div_ceil(100) - 1];
        serde_json::to_writer(
            &mut output,
            &serde_json::json!({"rows":rows.len(),"iterations":timings.len(),"load_ns":load_ns,"elapsed_ns":elapsed,"p50_ns":quantile(50),"p95_ns":quantile(95),"p99_ns":quantile(99),"throughput_per_second":timings.len() as f64*1e9/elapsed as f64}),
        )?;
        writeln!(output)?;
    }
    output.flush()?;
    Ok(())
}
