//! Offline concurrent semantic inference benchmark. No HTTP or activation authority.
use alr_models::{
    cache_policy::DecisionCacheEpoch,
    knowledge_artifact::{read_artifact_bounded, sha256_hex},
    semantic_compiler::SemanticCompilerModel,
    semantic_v95::{EncodedTextV95, SemanticRuntimeMemoryMode},
};
use anyhow::{ensure, Context, Result};
use serde_json::json;
use std::{
    sync::{Arc, Barrier},
    time::Instant,
};

const PAIRS: [(&str, &str); 12] = [
    (
        "The garden gate remains closed after the inspection",
        "The garden gate is open",
    ),
    (
        "A blue ceramic bowl sits on the wooden shelf",
        "The bowl is blue",
    ),
    (
        "The courier may return before the workshop closes",
        "The courier has returned",
    ),
    (
        "The mechanic replaced the rear brake pads on Tuesday",
        "The brakes were serviced",
    ),
    (
        "The reading room has no working ceiling lights",
        "The reading room is illuminated by ceiling lights",
    ),
    (
        "A small brass key is lying beside the notebook",
        "The notebook has a red cover",
    ),
    (
        "A porta da oficina permanece fechada depois da vistoria", // i18n-exempt: Portuguese factual-evaluation input fixture
        "A porta da oficina esta aberta", // i18n-exempt: Portuguese factual-evaluation input fixture
    ),
    (
        "O vaso verde esta sobre a bancada de madeira", // i18n-exempt: Portuguese factual-evaluation input fixture
        "O vaso e verde",
    ),
    (
        "Talvez o carteiro volte antes do almoco", // i18n-exempt: Portuguese factual-evaluation input fixture
        "O carteiro ja voltou",
    ),
    (
        "A professora entregou os livros aos alunos pela manha", // i18n-exempt: Portuguese factual-evaluation input fixture
        "Os alunos receberam livros",
    ),
    (
        "Nenhuma luminaria do corredor esta funcionando", // i18n-exempt: Portuguese factual-evaluation input fixture
        "As luminarias do corredor estao acesas", // i18n-exempt: Portuguese factual-evaluation input fixture
    ),
    (
        "A caixa de ferramentas esta ao lado da janela", // i18n-exempt: Portuguese factual-evaluation input fixture
        "A janela foi instalada ontem",
    ),
];

fn digest(e: &EncodedTextV95) -> String {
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
    ensure!(args.len() == 2, "artifact and f32|int8 required");
    let mode = match args[1].as_str() {
        "f32" => SemanticRuntimeMemoryMode::F32Dequantized,
        "int8" => SemanticRuntimeMemoryMode::Int8Compact,
        _ => anyhow::bail!("bad memory mode"),
    };
    let artifact = read_artifact_bounded(std::path::Path::new(&args[0]), 64 * 1024 * 1024)?;
    let pin = sha256_hex(&artifact);
    let model = SemanticCompilerModel::from_bytes(&artifact)?;
    drop(artifact);
    let v = model.spec.v95.as_ref().context("missing encoder")?;
    v.set_runtime_memory_mode(mode);
    let matrix_bytes = v.runtime_dequant_ram_bytes();
    let scopes: Vec<_> = (0..4)
        .map(|i| DecisionCacheEpoch {
            tenant_id: format!("fixture-{}", i % 2),
            model_digest: pin.clone(),
            adapter_generation: (i / 2) as u64,
            revocation_epoch: (i / 2) as u64,
            ..Default::default()
        })
        .collect();
    let mut expected = Vec::new();
    for (p, h) in PAIRS {
        ensure!(
            [p, h]
                .iter()
                .all(|t| v.tokenize_raw_pieces(t).len() <= v.max_seq_len.saturating_sub(2)),
            "fixture too long"
        );
        let a = v.encode_text(&model, p);
        let b = v.encode_text(&model, h);
        let probs = v.factual_relation_probs(&a, &b);
        ensure!(
            probs
                .iter()
                .all(|x| x.is_finite() && (0.0..=1.0).contains(x))
                && (probs.iter().sum::<f64>() - 1.0).abs() < 1e-5,
            "invalid output"
        );
        expected.push((digest(&a), digest(&b), probs.map(f64::to_bits)));
    }
    // Verify independently allocated cache entries for identical text in four
    // scope epochs. No cache invalidation or mode mutation during timed work.
    v.clear_text_cache();
    v.reset_text_cache_stats();
    let entries: Vec<_> = scopes
        .iter()
        .map(|s| v.encode_text_cached_scoped(&model, Some(s), PAIRS[0].0))
        .collect();
    for (i, a) in entries.iter().enumerate() {
        for b in &entries[..i] {
            ensure!(!Arc::ptr_eq(a, b), "scope reuse");
        }
        ensure!(
            Arc::ptr_eq(
                a,
                &v.encode_text_cached_scoped(&model, Some(&scopes[i]), PAIRS[0].0)
            ),
            "same scope cache miss"
        );
    }
    let isolation = v.text_cache_stats();
    ensure!(
        isolation.hits == 4 && isolation.misses == 4 && isolation.entries == 4,
        "scope counters mismatch"
    );
    drop(entries);
    let mut rows = Vec::new();
    for clients in [1usize, 8, 32] {
        for hot in [false, true] {
            v.clear_text_cache();
            if hot {
                for s in &scopes {
                    for (p, h) in PAIRS {
                        let _ = v.encode_text_cached_scoped(&model, Some(s), p);
                        let _ = v.encode_text_cached_scoped(&model, Some(s), h);
                    }
                }
            }
            v.reset_text_cache_stats();
            let count = if hot { 384usize } else { 192usize };
            let start = Instant::now();
            let barrier = Barrier::new(clients);
            let expected = &expected;
            let model = &model;
            let scopes = &scopes;
            let barrier = &barrier;
            let samples = std::thread::scope(|scope| -> Result<Vec<f64>> {
                let handles: Vec<_> = (0..clients)
                    .map(|worker| {
                        scope.spawn(move || -> Result<Vec<f64>> {
                            let mut times = Vec::new();
                            barrier.wait();
                            for i in (worker..count).step_by(clients) {
                                let idx = i % PAIRS.len();
                                let (p, h) = PAIRS[idx];
                                let ep = &scopes[(i / PAIRS.len()) % scopes.len()];
                                let t = Instant::now();
                                let (a, b) = if hot {
                                    (
                                        v.encode_text_cached_scoped(model, Some(ep), p),
                                        v.encode_text_cached_scoped(model, Some(ep), h),
                                    )
                                } else {
                                    (
                                        Arc::new(v.encode_text(model, p)),
                                        Arc::new(v.encode_text(model, h)),
                                    )
                                };
                                let probs = v.factual_relation_probs(&a, &b);
                                times.push(t.elapsed().as_secs_f64() * 1e3);
                                ensure!(
                                    digest(&a) == expected[idx].0
                                        && digest(&b) == expected[idx].1
                                        && probs.map(f64::to_bits) == expected[idx].2,
                                    "concurrent output mismatch"
                                );
                            }
                            Ok(times)
                        })
                    })
                    .collect();
                let mut all = Vec::with_capacity(count);
                for h in handles {
                    all.extend(h.join().map_err(|_| anyhow::anyhow!("worker panic"))??);
                }
                Ok(all)
            })?;
            let wall = start.elapsed().as_secs_f64();
            let mut samples = samples;
            samples.sort_by(f64::total_cmp);
            ensure!(samples.len() == count, "incomplete requests");
            let cache = v.text_cache_stats();
            if hot {
                ensure!(
                    cache.misses == 0 && cache.hits == 2 * count as u64,
                    "hot cache did not stay hot"
                );
            } else {
                ensure!(
                    cache.hits == 0 && cache.misses == 0,
                    "uncached route used cache"
                );
            }
            let at = |p: f64| samples[((count as f64 * p).ceil() as usize) - 1];
            rows.push(json!({"clients":clients,"phase":if hot{"hot_scoped"}else{"uncached"},"requests":count,"verified":count,"p50_ms":at(0.5),"p95_ms":at(0.95),"p99_ms":at(0.99),"wall_rps_including_verification":count as f64/wall,"cache":cache}));
        }
    }
    println!(
        "{}",
        json!({"research_only":true,"formal_qualification":false,"action_authorized":false,"source_snapshot":option_env!("ALR_SOURCE_SNAPSHOT"),"candidate_sha256":pin,"mode":args[1],"matrix_bytes":matrix_bytes,"fixture_sha256":sha256_hex(&serde_json::to_vec(&PAIRS)?),"isolation":isolation,"rows":rows})
    );
    Ok(())
}
