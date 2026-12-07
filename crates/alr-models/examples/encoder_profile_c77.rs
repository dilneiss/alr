//! Read-only, label-free CPU timing and relation parity probe. No training.
use alr_models::{
    decisions::check_json_depth,
    knowledge_artifact::{read_artifact_bounded, sha256_hex},
    semantic_compiler::SemanticCompilerModel,
    semantic_v95::{EncodedTextV95, SemanticRuntimeMemoryMode, SemanticV95StageProfile},
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeSet, hint::black_box, time::Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    id: String,
    premise: String,
    hypothesis: String,
}

fn elapsed_us(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1e6
}

fn stats(mut v: Vec<f64>) -> Value {
    if v.is_empty() {
        return json!({"samples":0});
    }
    v.sort_by(f64::total_cmp);
    let at = |p: f64| v[((v.len() as f64 * p).ceil() as usize).saturating_sub(1)];
    json!({"samples":v.len(),"p50_us":at(0.5),"p95_us":at(0.95),"p99_us":at(0.99),"mean_us":v.iter().sum::<f64>()/v.len() as f64})
}

fn checked_probs(p: [f64; 3]) -> Result<[f64; 3]> {
    ensure!(
        p.iter().all(|x| x.is_finite() && (0.0..=1.0).contains(x))
            && (p.iter().sum::<f64>() - 1.0).abs() < 1e-5,
        "invalid probabilities"
    );
    Ok(p)
}

fn encoded_digest(e: &EncodedTextV95) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update((e.token_count as u64).to_le_bytes());
    let choice = e.choice_sent_vec.as_deref().map(|v| &v[..]).unwrap_or(&[]);
    for v in [
        &e.sent_vec[..],
        choice,
        &e.tok_vecs,
        &e.xa_vecs,
        &e.noul_xa_vecs,
        &e.factual_xa_vecs,
    ] {
        h.update((v.len() as u64).to_le_bytes());
        for x in v {
            h.update(x.to_bits().to_le_bytes());
        }
    }
    hex::encode(h.finalize())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        args.len() == 3,
        "expected artifact, label-free pair inventory, f32|int8"
    );
    let mode = match args[2].as_str() {
        "f32" => SemanticRuntimeMemoryMode::F32Dequantized,
        "int8" => SemanticRuntimeMemoryMode::Int8Compact,
        _ => anyhow::bail!("invalid memory mode"),
    };
    let raw = read_artifact_bounded(std::path::Path::new(&args[1]), 8 * 1024 * 1024)?;
    let value: Value = serde_json::from_slice(&raw)?;
    check_json_depth(&value, 8)?;
    let pairs: Vec<Pair> = serde_json::from_value(value)?;
    ensure!((1..=4096).contains(&pairs.len()), "invalid inventory size");
    let mut ids = BTreeSet::new();
    for row in &pairs {
        ensure!(
            !row.id.is_empty() && row.id.len() <= 128 && ids.insert(&row.id),
            "invalid or duplicate ID"
        );
    }
    let artifact = read_artifact_bounded(std::path::Path::new(&args[0]), 64 * 1024 * 1024)?;
    let start = Instant::now();
    let model = SemanticCompilerModel::from_bytes(&artifact)?;
    let load_us = elapsed_us(start);
    let v = model
        .spec
        .v95
        .as_ref()
        .context("missing semantic representation")?;
    v.set_runtime_memory_mode(mode);
    let start = Instant::now();
    let matrix_bytes = v.runtime_dequant_ram_bytes();
    let runtime_init_us = elapsed_us(start);
    let budget = v.max_seq_len.saturating_sub(2);
    let mut results = Vec::with_capacity(pairs.len());
    let (mut encode, mut pair, mut warm, mut cached) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut profile = SemanticV95StageProfile {
        collect_gelu_distribution: std::env::var_os("ALR_RESEARCH_GELU_DISTRIBUTION").is_some(),
        ..Default::default()
    };
    v.clear_text_cache();
    v.reset_text_cache_stats();
    // Exclude rather than silently truncate. One cold uncached pair, then a
    // cache-fill and a repeat of that exact pair. Report actual hit counts.
    for row in &pairs {
        if [&row.premise, &row.hypothesis].iter().any(|t| {
            t.trim().is_empty() || t.len() > 512 || v.tokenize_raw_pieces(t).len() > budget
        }) {
            results.push(json!({"id":row.id,"excluded":"empty_or_over_budget"}));
            continue;
        }
        let start = Instant::now();
        let p = v.encode_text_profiled(&model, &row.premise, &mut profile);
        let h = v.encode_text_profiled(&model, &row.hypothesis, &mut profile);
        encode.push(elapsed_us(start));
        let start = Instant::now();
        let probs = checked_probs(black_box(v.factual_relation_probs(&p, &h)))?;
        pair.push(elapsed_us(start));
        let legacy = checked_probs(v.cross_attend_pair_noul_only(&p, &h).0)?;
        let start = Instant::now();
        let a = v.encode_text_cached(&model, &row.premise);
        let b = v.encode_text_cached(&model, &row.hypothesis);
        let filled = checked_probs(v.factual_relation_probs(&a, &b))?;
        cached.push(elapsed_us(start));
        let start = Instant::now();
        let a = v.encode_text_cached(&model, &row.premise);
        let b = v.encode_text_cached(&model, &row.hypothesis);
        let repeated = checked_probs(v.factual_relation_probs(&a, &b))?;
        warm.push(elapsed_us(start));
        ensure!(
            probs == filled && probs == repeated,
            "cached relation differs from uncached"
        );
        results.push(json!({"id":row.id,"probs":probs,"legacy":legacy,"tokens":[p.token_count,h.token_count],"encoding_sha256":[encoded_digest(&p),encoded_digest(&h)]}));
    }
    let cache = v.text_cache_stats();
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({
            "research_only":true,"formal_qualification":false,"action_authorized":false,
            "source_snapshot":option_env!("ALR_SOURCE_SNAPSHOT"),"candidate_sha256":sha256_hex(&artifact),"inventory_sha256":sha256_hex(&raw),"mode":args[2],"label_order":["entailment","neutral","contradiction"],"artifact_bytes":artifact.len(),"weight_ram_bytes":model.weight_ram_bytes(),"dequant_matrix_bytes":matrix_bytes,"load_us":load_us,"runtime_init_us":runtime_init_us,"uncached_encode_pair":stats(encode),"preencoded_relation":stats(pair),"cache_fill_or_hit_pair":stats(cached),"immediate_repeat_pair":stats(warm),"cache":{"hits":cache.hits,"misses":cache.misses,"entries":cache.entries},"encoder_profile":profile,"rows":results
        }),
    )?;
    Ok(())
}
