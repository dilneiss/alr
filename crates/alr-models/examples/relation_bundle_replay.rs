//! Research replay and bounded single/multi-threaded in-process benchmark.
use alr_models::research_relation_bundle::{
    LookupProfile, RelationBatchPool, RelationBatchScratch, RelationBundle, RelationPrediction,
    RelationScratch, MAX_BATCH_ROWS, MAX_BATCH_TEXT_BYTES, MAX_BATCH_WORKERS,
};
use std::io::{self, BufRead, Read, Write};
use std::sync::{Arc, Barrier};
use std::time::Instant;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    premise: String,
    hypothesis: String,
}

// A UTF-8 byte can occupy up to six bytes in escaped JSON. Bound the framing
// separately from the decoded text budget, including keys and whitespace.
const MAX_BATCH_LINE_BYTES: usize = 6 * MAX_BATCH_TEXT_BYTES + 64 * MAX_BATCH_ROWS;

fn replay_batches(
    model: Arc<RelationBundle>,
    input: &mut impl BufRead,
    output: &mut impl Write,
    workers: Option<usize>,
    mode: &str,
) -> anyhow::Result<()> {
    let mut line = String::new();
    let mut scratch = RelationScratch::default();
    let mut parallel_scratch = RelationBatchScratch::default();
    let mut predictions = Vec::new();
    let mut pool = match mode {
        "--batch-pool" | "--batch-shared" | "--batch-prepared" | "--batch-balanced"
        | "--batch-adaptive" => {
            let n = workers.ok_or_else(|| anyhow::anyhow!("missing pool worker count"))?;
            Some(if mode == "--batch-adaptive" {
                RelationBatchPool::new_adaptive(Arc::clone(&model), n)?
            } else if mode == "--batch-balanced" {
                RelationBatchPool::new_balanced(Arc::clone(&model), n)?
            } else if mode == "--batch-prepared" {
                RelationBatchPool::new_with_parallel_features(Arc::clone(&model), n)?
            } else if mode == "--batch-shared" {
                RelationBatchPool::new_with_shared_features(Arc::clone(&model), n)?
            } else {
                RelationBatchPool::new(Arc::clone(&model), n)?
            })
        }
        _ => None,
    };
    loop {
        line.clear();
        let n = (&mut *input)
            .take((MAX_BATCH_LINE_BYTES + 1) as u64)
            .read_line(&mut line)?;
        if n == 0 {
            break;
        }
        anyhow::ensure!(n <= MAX_BATCH_LINE_BYTES, "oversized batch frame");
        let rows: Vec<Row> = serde_json::from_str(&line)?;
        anyhow::ensure!(
            (1..=MAX_BATCH_ROWS).contains(&rows.len()),
            "batch row limit"
        );
        let pairs = rows
            .iter()
            .map(|row| (row.premise.as_str(), row.hypothesis.as_str()))
            .collect::<Vec<_>>();
        if let Some(pool) = &mut pool {
            pool.predict_batch_into(&pairs, &mut predictions)?;
        } else if let Some(workers) = workers {
            model.predict_batch_parallel_into(
                &pairs,
                workers,
                &mut parallel_scratch,
                &mut predictions,
            )?;
        } else {
            model.predict_batch_into(&pairs, &mut scratch, &mut predictions)?;
        }
        serde_json::to_writer(&mut *output, &predictions)?;
        writeln!(output)?;
    }
    output.flush()?;
    Ok(())
}

fn parallel_benchmark(
    model: &RelationBundle,
    rows: &[Row],
    workers: usize,
    load_ns: u128,
) -> anyhow::Result<serde_json::Value> {
    anyhow::ensure!(
        !rows.is_empty() && (1..=16).contains(&workers),
        "invalid parallel benchmark inventory"
    );
    let expected: Vec<RelationPrediction> = rows
        .iter()
        .map(|r| model.predict(&r.premise, &r.hypothesis))
        .collect::<Result<_, _>>()?;
    let iterations = rows.len() * 10;
    let ready = Barrier::new(workers + 1);
    let (elapsed, mut timings, worker_counts) = std::thread::scope(|scope| -> anyhow::Result<_> {
        let mut handles = Vec::with_capacity(workers);
        for worker in 0..workers {
            let ready = &ready;
            let expected = &expected;
            handles.push(scope.spawn(move || -> anyhow::Result<Vec<u128>> {
                let mut times = Vec::with_capacity(iterations.div_ceil(workers));
                let mut scratch = RelationScratch::default();
                ready.wait();
                for i in (worker..iterations).step_by(workers) {
                    let index = i % rows.len();
                    let row = &rows[index];
                    let one = Instant::now();
                    let prediction = std::hint::black_box(model.predict_with_scratch(
                        &row.premise,
                        &row.hypothesis,
                        &mut scratch,
                    )?);
                    times.push(one.elapsed().as_nanos());
                    anyhow::ensure!(
                        prediction == expected[index],
                        "concurrent prediction mismatch at index {index}"
                    );
                }
                Ok(times)
            }));
        }
        let start = Instant::now();
        ready.wait();
        let mut all = Vec::with_capacity(iterations);
        let mut counts = Vec::with_capacity(workers);
        for handle in handles {
            let mut times = handle
                .join()
                .map_err(|_| anyhow::anyhow!("benchmark worker panicked"))??;
            counts.push(times.len());
            all.append(&mut times);
        }
        Ok((start.elapsed().as_nanos(), all, counts))
    })?;
    anyhow::ensure!(
        timings.len() == iterations && elapsed > 0,
        "incomplete benchmark"
    );
    timings.sort_unstable();
    let quantile = |percent: usize| timings[(timings.len() * percent).div_ceil(100) - 1];
    Ok(
        serde_json::json!({"rows":rows.len(),"iterations":iterations,"workers":workers,"worker_counts":worker_counts,"exact_predictions":iterations,"load_ns":load_ns,"elapsed_ns":elapsed,"p50_ns":quantile(50),"p95_ns":quantile(95),"p99_ns":quantile(99),"throughput_per_second":iterations as f64*1e9/elapsed as f64}),
    )
}

fn batch_benchmark(
    model: RelationBundle,
    rows: &[Row],
    mode: &str,
    size: usize,
    workers: usize,
    load_ns: u128,
) -> anyhow::Result<serde_json::Value> {
    anyhow::ensure!(!rows.is_empty(), "empty benchmark");
    anyhow::ensure!(
        (1..=MAX_BATCH_ROWS).contains(&size) && (1..=MAX_BATCH_WORKERS).contains(&workers),
        "batch benchmark limits"
    );
    anyhow::ensure!(
        matches!(
            mode,
            "scalar"
                | "sequential"
                | "scoped"
                | "pool"
                | "shared"
                | "prepared"
                | "balanced"
                | "adaptive"
        ),
        "unknown batch benchmark mode"
    );
    anyhow::ensure!(
        !matches!(mode, "scalar" | "sequential") || workers == 1,
        "single-worker mode requires one worker"
    );
    let model = Arc::new(model);
    let pairs = rows
        .iter()
        .map(|r| (r.premise.as_str(), r.hypothesis.as_str()))
        .collect::<Vec<_>>();
    let expected = pairs
        .iter()
        .map(|&(a, b)| model.predict(a, b))
        .collect::<Result<Vec<_>, _>>()?;
    let start = Instant::now();
    let mut pool = match mode {
        "pool" => Some(RelationBatchPool::new(Arc::clone(&model), workers)?),
        "adaptive" => Some(RelationBatchPool::new_adaptive(
            Arc::clone(&model),
            workers,
        )?),
        "balanced" => Some(RelationBatchPool::new_balanced(
            Arc::clone(&model),
            workers,
        )?),
        "shared" => Some(RelationBatchPool::new_with_shared_features(
            Arc::clone(&model),
            workers,
        )?),
        "prepared" => Some(RelationBatchPool::new_with_parallel_features(
            Arc::clone(&model),
            workers,
        )?),
        _ => None,
    };
    let setup_ns = start.elapsed().as_nanos();
    let mut scratch = RelationScratch::default();
    let mut parallel = RelationBatchScratch::default();
    let mut output = Vec::new();
    let mut invoke =
        |chunk: &[(&str, &str)], reference: &[RelationPrediction]| -> anyhow::Result<u128> {
            let start = Instant::now();
            match mode {
                "scalar" => {
                    output.clear();
                    for &(a, b) in chunk {
                        output.push(model.predict_with_scratch(a, b, &mut scratch)?);
                    }
                }
                "sequential" => model.predict_batch_into(chunk, &mut scratch, &mut output)?,
                "scoped" => {
                    model.predict_batch_parallel_into(chunk, workers, &mut parallel, &mut output)?
                }
                "pool" | "shared" | "prepared" | "balanced" | "adaptive" => pool
                    .as_mut()
                    .expect("pool mode")
                    .predict_batch_into(chunk, &mut output)?,
                _ => unreachable!(),
            }
            let elapsed = start.elapsed().as_nanos();
            anyhow::ensure!(
                std::hint::black_box(&output) == reference,
                "batch benchmark prediction mismatch"
            );
            Ok(elapsed)
        };
    // One untimed pass, then ten complete passes. The measured unit is a
    // whole chunk, not a per-item latency or an online serving SLA.
    // Keep output comparison in the wall throughput but outside chunk timing.
    let mut times = Vec::with_capacity(rows.len().div_ceil(size) * 10);
    let mut elapsed = 0;
    for pass in 0..=10 {
        let start = Instant::now();
        for (chunk, reference) in pairs.chunks(size).zip(expected.chunks(size)) {
            let duration = invoke(chunk, reference)?;
            if pass > 0 {
                times.push(duration);
            }
        }
        if pass > 0 {
            elapsed += start.elapsed().as_nanos();
        }
    }
    let iterations = rows.len() * 10;
    anyhow::ensure!(
        elapsed > 0 && times.len() == rows.len().div_ceil(size) * 10,
        "incomplete batch benchmark"
    );
    times.sort_unstable();
    let q = |p: usize| times[(times.len() * p).div_ceil(100) - 1];
    Ok(
        serde_json::json!({"mode":mode,"batch_size":size,"workers":workers,"rows":rows.len(),"iterations":iterations,"batches":times.len(),"exact_predictions":iterations,"load_ns":load_ns,"setup_ns":setup_ns,"elapsed_ns":elapsed,"batch_p50_ns":q(50),"batch_p95_ns":q(95),"batch_p99_ns":q(99),"throughput_per_second":iterations as f64*1e9/elapsed as f64}),
    )
}

fn profile_batches(
    model: RelationBundle,
    rows: &[Row],
    mode: &str,
    size: usize,
    workers: usize,
    load_ns: u128,
) -> anyhow::Result<serde_json::Value> {
    anyhow::ensure!(
        !rows.is_empty() && (1..=MAX_BATCH_ROWS).contains(&size),
        "profile batch limits"
    );
    anyhow::ensure!(
        (1..=MAX_BATCH_WORKERS).contains(&workers),
        "profile worker limits"
    );
    let model = Arc::new(model);
    let pairs = rows
        .iter()
        .map(|r| (r.premise.as_str(), r.hypothesis.as_str()))
        .collect::<Vec<_>>();
    let expected = pairs
        .iter()
        .map(|&(a, b)| model.predict(a, b))
        .collect::<Result<Vec<_>, _>>()?;
    let mut pool = match mode {
        "pool" => RelationBatchPool::new(Arc::clone(&model), workers)?,
        "adaptive" => RelationBatchPool::new_adaptive(Arc::clone(&model), workers)?,
        "balanced" => RelationBatchPool::new_balanced(Arc::clone(&model), workers)?,
        "shared" => RelationBatchPool::new_with_shared_features(Arc::clone(&model), workers)?,
        "prepared" => RelationBatchPool::new_with_parallel_features(Arc::clone(&model), workers)?,
        _ => anyhow::bail!("profile mode must be pool, shared, prepared, balanced or adaptive"),
    };
    let mut output = Vec::new();
    let mut samples = Vec::new();
    for pass in 0..=10 {
        for (chunk, reference) in pairs.chunks(size).zip(expected.chunks(size)) {
            let metrics = pool.predict_batch_profiled_into(chunk, &mut output)?;
            anyhow::ensure!(
                std::hint::black_box(&output) == reference,
                "profile prediction mismatch"
            );
            if pass > 0 {
                samples.push(metrics);
            }
        }
    }
    Ok(
        serde_json::json!({"mode":mode,"batch_size":size,"workers":workers,"rows":rows.len(),"exact_predictions":rows.len()*10,"load_ns":load_ns,"samples":samples}),
    )
}

fn main() -> anyhow::Result<()> {
    let mut args: Vec<_> = std::env::args().collect();
    let profile = if args.len() >= 5 && args[args.len() - 2] == "--profile" {
        let profile: LookupProfile = args.pop().expect("length checked").parse()?;
        args.pop();
        profile
    } else {
        LookupProfile::default()
    };
    anyhow::ensure!(
        args.len() == 3
            || (args.len() == 4 && matches!(args[3].as_str(), "--bench" | "--vocab-storage" | "--batch"))
            || (args.len() == 5 && matches!(args[3].as_str(), "--bench-threads" | "--batch-threads" | "--batch-pool" | "--batch-shared" | "--batch-prepared" | "--batch-balanced" | "--batch-adaptive"))
            || (args.len() == 7 && matches!(args[3].as_str(),"--bench-batch"|"--profile-batch")),
        "usage: relation_bundle_replay BUNDLE SHA [--bench | --bench-threads N | --vocab-storage | --batch | --batch-threads N | --batch-pool N | --batch-shared N | --batch-prepared N | --batch-balanced N | --batch-adaptive N | --bench-batch MODE SIZE WORKERS | --profile-batch MODE SIZE WORKERS] [--profile compact|short-hash|performance]"
    );
    let workers = if args.len() == 5 {
        let n: usize = args[4].parse()?;
        anyhow::ensure!(
            (1..=MAX_BATCH_WORKERS).contains(&n),
            "workers must be in 1..=16"
        );
        Some(n)
    } else {
        None
    };
    let digest: [u8; 32] = hex::decode(&args[2])?
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid digest length"))?;
    let start = Instant::now();
    let model = RelationBundle::load_with_profile(std::fs::File::open(&args[1])?, digest, profile)?;
    let load_ns = start.elapsed().as_nanos();
    if args.get(3).is_some_and(|s| s == "--vocab-storage") {
        println!("{}", serde_json::to_string(&model.vocabulary_storage())?);
        return Ok(());
    }
    let mut input = io::stdin().lock();
    let mut output = io::BufWriter::new(io::stdout().lock());
    if args.get(3).is_some_and(|s| {
        matches!(
            s.as_str(),
            "--batch"
                | "--batch-threads"
                | "--batch-pool"
                | "--batch-shared"
                | "--batch-prepared"
                | "--batch-balanced"
                | "--batch-adaptive"
        )
    }) {
        return replay_batches(Arc::new(model), &mut input, &mut output, workers, &args[3]);
    }
    let mut line = String::new();
    let bench = args.len() >= 4;
    let mut rows = Vec::new();
    let mut input_bytes = 0usize;
    let mut scratch = RelationScratch::default();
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
            serde_json::to_writer(
                &mut output,
                &model.predict_with_scratch(&row.premise, &row.hypothesis, &mut scratch)?,
            )?;
            writeln!(output)?;
        }
    }
    if args.get(3).is_some_and(|s| s == "--profile-batch") {
        serde_json::to_writer(
            &mut output,
            &profile_batches(
                model,
                &rows,
                &args[4],
                args[5].parse()?,
                args[6].parse()?,
                load_ns,
            )?,
        )?;
        writeln!(output)?;
        output.flush()?;
        return Ok(());
    }
    if args.get(3).is_some_and(|s| s == "--bench-batch") {
        serde_json::to_writer(
            &mut output,
            &batch_benchmark(
                model,
                &rows,
                &args[4],
                args[5].parse()?,
                args[6].parse()?,
                load_ns,
            )?,
        )?;
        writeln!(output)?;
        output.flush()?;
        return Ok(());
    }
    if let Some(workers) = workers {
        serde_json::to_writer(
            &mut output,
            &parallel_benchmark(&model, &rows, workers, load_ns)?,
        )?;
        writeln!(output)?;
    } else if bench {
        anyhow::ensure!(!rows.is_empty(), "empty benchmark");
        for row in &rows {
            std::hint::black_box(model.predict_with_scratch(
                &row.premise,
                &row.hypothesis,
                &mut scratch,
            )?);
        }
        let mut timings = Vec::with_capacity(rows.len() * 10);
        let start = Instant::now();
        for _ in 0..10 {
            for row in &rows {
                let one = Instant::now();
                std::hint::black_box(model.predict_with_scratch(
                    &row.premise,
                    &row.hypothesis,
                    &mut scratch,
                )?);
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
