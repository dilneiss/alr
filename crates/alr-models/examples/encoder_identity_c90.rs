//! C90: offline frozen encoder identity and cache-cost probe.
use alr_models::{
    cache_policy::DecisionCacheEpoch,
    continual_semantic::encoder_digest_of,
    knowledge_artifact::{read_artifact_bounded, sha256_hex},
    semantic_compiler::SemanticCompilerModel,
    semantic_v95::{EncodedTextV95, SemanticRuntimeMemoryMode},
};
use anyhow::{ensure, Context, Result};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{hint::black_box, path::Path, time::Instant};

const BASE: &str = "5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8";
const TEXTS: [&str; 4] = [
    "The garden gate remains closed after inspection",
    "A blue ceramic bowl sits on the wooden shelf",
    "A porta da oficina permanece fechada depois da vistoria", // i18n-exempt: Portuguese factual-evaluation input fixture
    "O vaso verde esta sobre a bancada de madeira", // i18n-exempt: Portuguese factual-evaluation input fixture
];

fn digest(e: &EncodedTextV95) -> String {
    let mut h = Sha256::new();
    h.update((e.token_count as u64).to_le_bytes());
    for v in [
        &e.sent_vec[..],
        e.choice_sent_vec.as_deref().map(|v| &v[..]).unwrap_or(&[]),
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

fn time_ns<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let start = Instant::now();
    let value = black_box(f());
    (value, start.elapsed().as_secs_f64() * 1e9)
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(args.len() == 2, "artifact and mode required");
    let mode = match args[1].as_str() {
        "f32" => SemanticRuntimeMemoryMode::F32Dequantized,
        "int8" => SemanticRuntimeMemoryMode::Int8Compact,
        _ => anyhow::bail!("invalid mode"),
    };
    let raw = read_artifact_bounded(Path::new(&args[0]), 64 * 1024 * 1024)?;
    ensure!(sha256_hex(&raw) == BASE, "frozen artifact mismatch");
    let mut rows = Vec::new();
    for _ in 0..3 {
        let (model, load_ns) = time_ns(|| SemanticCompilerModel::from_bytes(&raw));
        let model = model?;
        let v = model.spec.v95.as_ref().context("missing V95 encoder")?;
        ensure!(v.set_runtime_memory_mode(mode), "mode rejected");
        let (identity, identity_cold_ns) = time_ns(|| model.content_identity());
        let (encoder, encoder_cold_ns) = time_ns(|| encoder_digest_of(&model));
        let (_, identity_warm_ns) = time_ns(|| {
            for _ in 0..10_000 {
                black_box(model.content_identity());
            }
        });
        let (_, encoder_warm_ns) = time_ns(|| {
            for _ in 0..10_000 {
                black_box(encoder_digest_of(&model));
            }
        });
        let (_, runtime_init_ns) = time_ns(|| v.runtime_dequant_ram_bytes());
        let epoch = DecisionCacheEpoch {
            tenant_id: "c90-offline".into(),
            model_digest: BASE.into(),
            ..Default::default()
        };
        v.clear_text_cache();
        v.reset_text_cache_stats();
        let mut outputs = Vec::new();
        let mut cold_ns = Vec::new();
        for text in TEXTS {
            let expected = digest(&v.encode_text(&model, text));
            let (actual, elapsed) =
                time_ns(|| v.encode_text_cached_scoped(&model, Some(&epoch), text));
            ensure!(digest(&actual) == expected, "cold cache output mismatch");
            outputs.push(expected);
            cold_ns.push(elapsed);
        }
        let (_, warm_ns) = time_ns(|| {
            for i in 0..10_000 {
                black_box(v.encode_text_cached_scoped(
                    &model,
                    Some(&epoch),
                    TEXTS[i % TEXTS.len()],
                ));
            }
        });
        let stats = v.text_cache_stats();
        ensure!(
            stats.hits == 10_000 && stats.misses == 4 && stats.entries == 4,
            "cache accounting mismatch"
        );
        for (text, expected) in TEXTS.iter().zip(&outputs) {
            ensure!(
                digest(&v.encode_text_cached_scoped(&model, Some(&epoch), text)) == *expected,
                "warm cache output mismatch"
            );
        }
        rows.push(json!({
            "load_ns":load_ns,"identity_cold_ns":identity_cold_ns,
            "identity_warm_ns_per_call":identity_warm_ns/10_000.0,
            "encoder_first_ns":encoder_cold_ns,"encoder_warm_ns_per_call":encoder_warm_ns/10_000.0,
            "runtime_init_ns":runtime_init_ns,"cold_cache_ns":cold_ns,
            "warm_cache_ns_per_call":warm_ns/10_000.0,"cache_hits":stats.hits,
            "cache_misses":stats.misses,"cache_entries":stats.entries,
            "content_identity":hex::encode(identity),"encoder_identity":encoder,"output_digests":outputs
        }));
    }
    for row in &rows[1..] {
        for key in ["content_identity", "encoder_identity", "output_digests"] {
            ensure!(row[key] == rows[0][key], "unstable {key}");
        }
    }
    println!(
        "{}",
        json!({
            "development_only":true,"formal_qualification":false,"promotion_eligible":false,
            "source_snapshot":option_env!("ALR_SOURCE_SNAPSHOT"),"base_sha256":BASE,
            "mode":args[1],"rows":rows
        })
    );
    Ok(())
}
