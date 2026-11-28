//! V4 Choice experiments.
//!
//! Strategies compared on the frozen Kit-JEV catalog with the v2 partitions:
//!
//! * **A** lexical baseline (the exact production scorer);
//! * **B** all-option semantic ranking over descriptions only;
//! * **B2** semantic ranking with the option *name* prepended, to expose how
//!   much of the score comes from the class identifier rather than the meaning;
//! * **C** hybrid of standardized lexical and semantic scores, weight chosen on
//!   `dev` only;
//! * **D** selective NLI rerank of the lexical top-3.
//!
//! Candidate recall (Recall@1/3/5/10) is measured first: a reranker cannot
//! recover an option that never entered the shortlist.
//!
//! ```text
//! cargo run -p alr-cli --release --example v4_choice -- --out data/audit/v4-choice-eval.json
//! ```

use alr_cli::kit_eval::{compare, Outcome};
use alr_cli::kit_jev::{load_catalog, KitCatalog};
use alr_cli::kit_split_v2::partition_of;
use alr_models::cognitive::{
    brier_score, expected_calibration_error, log_loss, ConfidenceObservation, ConfusionMatrix,
};
use alr_models::jev_playground::{JevAnswerOutput, JevQuestionInput, JevTypedJudgeEngine};
use alr_semantic::encoder::cosine;
use alr_semantic::{
    E5OnnxEncoder, EntailmentBackend, EntailmentLabel, ModelStore, NliOnnxBackend, SemanticEncoder,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

const BATCH: usize = 32;
const STRATEGIES: [&str; 5] = [
    "A_lexical",
    "B_semantic",
    "B2_semantic_named",
    "C_hybrid",
    "D_nli_rerank",
];
const PARTITIONS: [&str; 4] = ["dev", "calibration", "validation", "historical_holdout"];

/// (probabilities, predicted label, true label when the key is a single string,
/// correct, rank of the prediction).
type Row = (BTreeMap<String, f64>, String, Option<String>, bool, usize);

struct Check {
    partition: &'static str,
    /// Full state text, exactly what the production lexical engine sees.
    state: String,
    /// Message-level text the semantic model reads.
    query: String,
    instructions: Option<String>,
    expected: Value,
    truth: Option<String>,
    options: BTreeMap<String, String>,
}

struct Scored {
    lexical: BTreeMap<String, f32>,
    semantic: BTreeMap<String, f32>,
    semantic_named: BTreeMap<String, f32>,
    nli: Option<BTreeMap<String, f32>>,
    nli_micros: u128,
}

#[derive(Serialize, Default, Clone)]
struct Metrics {
    checks: usize,
    correct: usize,
    accuracy: f64,
    coverage: f64,
    macro_f1: Option<f64>,
    log_loss: Option<f64>,
    brier: Option<f64>,
    ece: Option<f64>,
    mean_correct_rank: Option<f64>,
    p50_micros: u128,
    p95_micros: u128,
    p99_micros: u128,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = arg_value("--out").unwrap_or_else(|| "data/audit/v4-choice-eval.json".into());
    let no_nli = std::env::args().any(|a| a == "--no-nli");

    let catalog = load_catalog()?;
    let checks = collect(&catalog)?;
    println!("choice checks with an answer key: {}", checks.len());
    for part in PARTITIONS {
        println!(
            "  {part}: {}",
            checks.iter().filter(|c| c.partition == part).count()
        );
    }

    let store = ModelStore::from_env();
    let encoder = E5OnnxEncoder::load(&store, "e5-small", 8)?;
    let encoder_manifest = store.manifest("e5-small")?;
    println!(
        "encoder: {} dim={}",
        encoder.model_id(),
        encoder.dimension()
    );

    // ---- encode every unique text once --------------------------------------
    let mut unique: Vec<(String, String)> = Vec::new(); // (cache key, text)
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for check in &checks {
        if seen.insert(format!("q{}", check.query)) {
            unique.push((format!("q{}", check.query), check.query.clone()));
        }
        for (name, desc) in &check.options {
            if seen.insert(format!("p{desc}")) {
                unique.push((format!("p{desc}"), desc.clone()));
            }
            let named = format!("{name}: {desc}");
            if seen.insert(format!("n{named}")) {
                unique.push((format!("n{named}"), named));
            }
        }
    }
    println!("unique texts: {}", unique.len());
    let mut cache: HashMap<String, Vec<f32>> = HashMap::new();
    let mut batch_micros: Vec<u128> = Vec::new();
    for chunk in unique.chunks(BATCH) {
        let texts: Vec<String> = chunk.iter().map(|(_, t)| t.clone()).collect();
        let started = Instant::now();
        let vectors = encoder.encode_batch(&texts)?;
        batch_micros.push(started.elapsed().as_micros());
        for ((key, _), vector) in chunk.iter().zip(vectors) {
            cache.insert(key.clone(), vector);
        }
    }
    let passage =
        |key: String, text: &str| -> Option<&Vec<f32>> { cache.get(&format!("{key}{text}")) };

    // ---- lexical scores + NLI rerank candidates -----------------------------
    let engine = JevTypedJudgeEngine::new();
    let nli = if no_nli {
        None
    } else {
        NliOnnxBackend::load(&store, "minilmv2-l6-mnli", 8).ok()
    };
    if nli.is_none() {
        println!("NLI rerank unavailable; strategy D will be reported as absent");
    }

    let mut scored: Vec<Scored> = Vec::with_capacity(checks.len());
    let mut lexical_ranks = Vec::new();
    for check in &checks {
        let detail = engine.choice_scores(
            &check.state,
            &JevQuestionInput {
                r#type: "choice".into(),
                instructions: check.instructions.clone(),
                proposition: None,
                criteria: Some(serde_json::to_value(&check.options)?),
                threshold: None,
            },
        )?;
        let lexical: BTreeMap<String, f32> = detail.scores.clone().into_iter().collect();
        let lexical_rank = check.truth.as_ref().and_then(|truth| detail.rank_of(truth));
        if let Some(rank) = lexical_rank {
            lexical_ranks.push(rank);
        }

        let state_vec = cache.get(&format!("q{}", check.query));
        let mut semantic = BTreeMap::new();
        let mut semantic_named = BTreeMap::new();
        if let Some(state_vec) = state_vec {
            for (name, desc) in &check.options {
                if let Some(v) = passage("p".into(), desc) {
                    semantic.insert(name.clone(), cosine(state_vec, v) * 10.0);
                }
                if let Some(v) = passage("n".into(), &format!("{name}: {desc}")) {
                    semantic_named.insert(name.clone(), cosine(state_vec, v) * 10.0);
                }
            }
        }

        let mut nli_scores = None;
        let mut nli_micros = 0u128;
        if let Some(backend) = &nli {
            let ranking: Vec<String> = detail
                .ranking()
                .into_iter()
                .map(|(n, _)| n)
                .take(3)
                .collect();
            let mut map = BTreeMap::new();
            for name in ranking {
                if let Some(desc) = check.options.get(&name) {
                    if let Ok(result) = backend.infer(&check.query, desc) {
                        let p_e = result.probability(EntailmentLabel::Entailment);
                        let p_c = result.probability(EntailmentLabel::Contradiction);
                        map.insert(name, ((p_e - p_c) * 10.0) as f32);
                        nli_micros += result.latency_micros;
                    }
                }
            }
            let _ = nli_micros;
            if !map.is_empty() {
                nli_scores = Some(map);
            }
        }

        scored.push(Scored {
            lexical,
            semantic,
            semantic_named,
            nli: nli_scores,
            nli_micros,
        });
    }

    let recall = |k: usize| -> f64 {
        if lexical_ranks.is_empty() {
            0.0
        } else {
            lexical_ranks.iter().filter(|r| **r <= k).count() as f64 / lexical_ranks.len() as f64
        }
    };
    let lexical_recall = json!({
        "n_with_string_key": lexical_ranks.len(),
        "recall_at_1": recall(1),
        "recall_at_3": recall(3),
        "recall_at_5": recall(5),
        "recall_at_10": recall(10),
        "mean_rank": lexical_ranks.iter().sum::<usize>() as f64 / lexical_ranks.len().max(1) as f64,
    });
    println!("lexical candidate recall: {lexical_recall}");

    // ---- hybrid weight selected on dev --------------------------------------
    let mut grid = Vec::new();
    for step in 0..=10 {
        let w = step as f64 / 10.0;
        let mut hits = 0usize;
        let mut n = 0usize;
        for (i, check) in checks.iter().enumerate() {
            if check.partition != "dev" {
                continue;
            }
            let combined = combine(&scored[i], w);
            n += 1;
            if correct_with(&combined, &check.expected) {
                hits += 1;
            }
        }
        grid.push((w, hits as f64 / n.max(1) as f64, n));
    }
    let best_w = grid.iter().cloned().fold((0.0, -1.0), |acc, cur| {
        if cur.1 > acc.1 {
            (cur.0, cur.1)
        } else {
            acc
        }
    });
    println!(
        "hybrid weight on dev: {:.1} -> {:.1}% (n={})",
        best_w.0,
        best_w.1 * 100.0,
        grid[0].2
    );

    // ---- evaluate every strategy on every partition -------------------------
    let mut strategies = serde_json::Map::new();
    let mut table = Vec::new();
    for strategy in STRATEGIES {
        let mut per_partition = serde_json::Map::new();
        for part in PARTITIONS {
            if !checks.iter().any(|c| c.partition == part) {
                continue;
            }
            let mut rows: Vec<Row> = Vec::new();
            let mut micros = Vec::new();
            for (i, check) in checks.iter().enumerate() {
                if check.partition != part {
                    continue;
                }
                let s = &scored[i];
                let (scores, temperature) = match strategy {
                    "A_lexical" => (s.lexical.clone(), 1.2),
                    "B_semantic" => (s.semantic.clone(), 1.0),
                    "B2_semantic_named" => (s.semantic_named.clone(), 1.0),
                    "C_hybrid" => (combine(s, best_w.0), 1.0),
                    "D_nli_rerank" => {
                        let Some(nli) = &s.nli else { continue };
                        let mut merged = s.lexical.clone();
                        for (name, score) in nli {
                            merged.insert(name.clone(), *score);
                        }
                        micros.push(s.nli_micros);
                        (merged, 1.0)
                    }
                    _ => unreachable!(),
                };
                if scores.is_empty() {
                    continue;
                }
                let (label, probs) = decide(&scores, temperature);
                let answer = JevAnswerOutput::Choice {
                    choice: label.clone(),
                    probabilities: probs.iter().map(|(k, v)| (k.clone(), *v)).collect(),
                    confidence: 0.9,
                };
                let correct = compare(&answer, &check.expected, "choice") == Outcome::Correct;
                let rank = probs
                    .iter()
                    .filter(|(_, p)| **p > probs.get(&label).copied().unwrap_or(1.0))
                    .count()
                    + 1;
                rows.push((probs, label, check.truth.clone(), correct, rank));
            }
            let m = metrics(&rows, &micros);
            if part == "dev" || part == "validation" {
                table.push(json!({
                    "strategy": strategy,
                    "partition": part,
                    "accuracy": m.accuracy,
                    "macro_f1": m.macro_f1,
                    "log_loss": m.log_loss,
                    "brier": m.brier,
                    "ece": m.ece,
                    "n": m.checks,
                }));
            }
            per_partition.insert(part.to_string(), serde_json::to_value(&m)?);
        }
        strategies.insert(strategy.to_string(), Value::Object(per_partition));
    }

    let payload = json!({
        "runner": "v4_choice",
        "engine": alr_semantic::SEMANTIC_ENGINE_VERSION,
        "dataset": "data/kit_jev_100.json",
        "encoder_model": encoder.model_id(),
        "encoder_manifest_sha256": encoder_manifest.compute_sha256(),
        "encoder_threads": encoder.threads(),
        "nli_model": nli.as_ref().map(|n| n.model_id().to_string()),
        "checks_total": checks.len(),
        "partitions": PARTITIONS.iter().map(|p| (p.to_string(), json!(checks.iter().filter(|c| c.partition == *p).count()))).collect::<serde_json::Map<String, Value>>(),
        "lexical_candidate_recall": lexical_recall,
        "hybrid_weight_grid_dev": grid.iter().map(|(w, a, n)| json!({"w": w, "accuracy": a, "n": n})).collect::<Vec<_>>(),
        "hybrid_weight_selected": best_w.0,
        "embedding_bytes": unique.len() * encoder.dimension() * 4,
        "strategies": strategies,
        "table": table,
    });
    if let Some(parent) = std::path::Path::new(&out).parent() {
        std::fs::create_dir_all(parent).ok();
    }
    std::fs::write(&out, serde_json::to_string_pretty(&payload)?)?;
    println!("wrote {out}");
    Ok(())
}

fn arg_value(flag: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}

fn collect(catalog: &KitCatalog) -> Result<Vec<Check>, Box<dyn std::error::Error>> {
    let mut out = Vec::new();
    for app in catalog.apps.iter().filter(|a| a.modelo) {
        let partition = partition_of(&app.id).as_str();
        // The sealed partition is reserved for one final, frozen evaluation. Running it here
        // would spend it on development-time comparison, so it is excluded by construction.
        if partition == "sealed_final" {
            continue;
        }
        for case in &app.casos {
            for (qid, question) in &case.request.questions {
                if question.r#type != "choice" {
                    continue;
                }
                let Some(expected) = case.esperado.get(qid) else {
                    continue;
                };
                if expected.is_null() {
                    continue;
                }
                let Some(criteria) = question.criteria.as_ref() else {
                    continue;
                };
                let options: BTreeMap<String, String> =
                    match serde_json::from_value(criteria.clone()) {
                        Ok(o) => o,
                        Err(_) => continue,
                    };
                if options.is_empty() {
                    continue;
                }
                let truth = match expected {
                    Value::String(s) => Some(s.clone()),
                    Value::Array(items) => items.iter().find_map(|v| v.as_str().map(String::from)),
                    _ => None,
                };
                let query = alr_semantic::semantic_query_text(&case.request.state.to_json());
                out.push(Check {
                    partition,
                    state: case.request.state.as_text(),
                    query,
                    instructions: question.instructions.clone(),
                    expected: expected.clone(),
                    truth,
                    options,
                });
            }
        }
    }
    Ok(out)
}

fn standardize(scores: &BTreeMap<String, f32>) -> BTreeMap<String, f32> {
    if scores.is_empty() {
        return BTreeMap::new();
    }
    let n = scores.len() as f32;
    let mean = scores.values().sum::<f32>() / n;
    let var = scores.values().map(|v| (v - mean).powi(2)).sum::<f32>() / n;
    let std = var.sqrt().max(1e-6);
    scores
        .iter()
        .map(|(k, v)| (k.clone(), (v - mean) / std))
        .collect()
}

fn combine(s: &Scored, w: f64) -> BTreeMap<String, f32> {
    let z_lex = standardize(&s.lexical);
    let z_sem = standardize(&s.semantic);
    let mut out = BTreeMap::new();
    for name in s.lexical.keys() {
        let a = w as f32 * z_lex.get(name).copied().unwrap_or(0.0);
        let b = (1.0 - w as f32) * z_sem.get(name).copied().unwrap_or(0.0);
        out.insert(name.clone(), a + b);
    }
    out
}

fn decide(scores: &BTreeMap<String, f32>, temperature: f32) -> (String, BTreeMap<String, f64>) {
    let max = scores.values().cloned().fold(f32::NEG_INFINITY, f32::max);
    let exp: BTreeMap<String, f32> = scores
        .iter()
        .map(|(k, v)| (k.clone(), ((v - max) / temperature).exp()))
        .collect();
    let sum: f32 = exp.values().sum::<f32>().max(1e-9);
    let probs: BTreeMap<String, f64> = exp
        .iter()
        .map(|(k, v)| (k.clone(), (*v / sum) as f64))
        .collect();
    let mut best = String::new();
    let mut best_p = -1.0f64;
    for (k, p) in &probs {
        if *p > best_p + 1e-12 || ((*p - best_p).abs() <= 1e-12 && k < &best) {
            best_p = *p;
            best = k.clone();
        }
    }
    (best, probs)
}

fn correct_with(scores: &BTreeMap<String, f32>, expected: &Value) -> bool {
    let (label, probs) = decide(scores, 1.0);
    let answer = JevAnswerOutput::Choice {
        choice: label,
        probabilities: probs.into_iter().collect(),
        confidence: 0.9,
    };
    compare(&answer, expected, "choice") == Outcome::Correct
}

fn metrics(rows: &[Row], micros: &[u128]) -> Metrics {
    if rows.is_empty() {
        return Metrics::default();
    }
    let mut correct = 0usize;
    let mut log_losses = Vec::new();
    let mut briers = Vec::new();
    let mut observations = Vec::new();
    let mut confusion = ConfusionMatrix::default();
    let mut rank_sum = 0.0;
    let mut rank_n = 0usize;
    for (probs, label, truth, ok, _rank) in rows {
        if *ok {
            correct += 1;
        }
        // Probabilistic metrics need the true label. Checks whose answer key is a
        // list of acceptable answers have no single truth, so they are scored for
        // accuracy only and excluded from log loss / Brier / macro-F1.
        if let Some(truth) = truth {
            log_losses.push(log_loss(probs, truth));
            briers.push(brier_score(probs, truth));
            confusion.add(truth, label);
        }
        let confidence = probs.values().cloned().fold(0.0, f64::max);
        observations.push(ConfidenceObservation::new(confidence, *ok));
        rank_sum += *_rank as f64;
        rank_n += 1;
    }
    let (ece, _) = expected_calibration_error(&observations, 10);
    Metrics {
        checks: rows.len(),
        correct,
        accuracy: correct as f64 / rows.len() as f64,
        coverage: 1.0,
        macro_f1: confusion.macro_f1(),
        log_loss: if log_losses.is_empty() {
            None
        } else {
            Some(log_losses.iter().sum::<f64>() / log_losses.len() as f64)
        },
        brier: if briers.is_empty() {
            None
        } else {
            Some(briers.iter().sum::<f64>() / briers.len() as f64)
        },
        ece: Some(ece),
        mean_correct_rank: Some(rank_sum / rank_n.max(1) as f64),
        p50_micros: percentile(micros, 0.50),
        p95_micros: percentile(micros, 0.95),
        p99_micros: percentile(micros, 0.99),
    }
}

fn percentile(values: &[u128], q: f64) -> u128 {
    if values.is_empty() {
        return 0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted[((sorted.len() as f64 - 1.0) * q).round() as usize]
}
