//! Offline concurrent semantic inference benchmark. No HTTP or activation authority.
use alr_models::{
    cache_policy::DecisionCacheEpoch,
    knowledge_artifact::{read_artifact_bounded, sha256_hex},
    semantic_compiler::SemanticCompilerModel,
    semantic_v95::{EncodedTextV95, SemanticRuntimeMemoryMode},
};
use anyhow::{ensure, Context, Result};
use serde_json::json;
use std::{sync::Barrier, time::Instant};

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
    ensure!(args.len() == 2, "artifact and mode required");
    let raw = read_artifact_bounded(std::path::Path::new(&args[0]), 64 * 1024 * 1024)?;
    let pin = sha256_hex(&raw);
    let model = SemanticCompilerModel::from_bytes(&raw)?;
    drop(raw);
    let v = model.spec.v95.as_ref().context("missing encoder")?;
    v.set_runtime_memory_mode(match args[1].as_str() {
        "f32" => SemanticRuntimeMemoryMode::F32Dequantized,
        "int8" => SemanticRuntimeMemoryMode::Int8Compact,
        _ => anyhow::bail!("bad mode"),
    });
    let mut rows = Vec::new();
    for clients in [8usize, 32] {
        for distinct in [false, true] {
            let mut wall = Vec::new();
            let mut times = Vec::new();
            let mut misses = 0;
            let mut hits = 0;
            for round in 0..8 {
                let texts: Vec<_> = (0..clients)
                    .map(|i| {
                        if distinct {
                            format!("{} item {}", PAIRS[i % 12].0, i)
                        } else {
                            PAIRS[round % 12].0.to_string()
                        }
                    })
                    .collect();
                let expected: Vec<_> = texts
                    .iter()
                    .map(|t| digest(&v.encode_text(&model, t)))
                    .collect();
                let epoch = DecisionCacheEpoch {
                    tenant_id: "cold-fixture".into(),
                    model_digest: pin.clone(),
                    ..Default::default()
                };
                v.clear_text_cache();
                v.reset_text_cache_stats();
                let start = Instant::now();
                let barrier = Barrier::new(clients);
                let results = std::thread::scope(|scope| -> Result<Vec<f64>> {
                    let handles: Vec<_> = (0..clients)
                        .map(|i| {
                            let text = &texts[i];
                            let expected = &expected[i];
                            let epoch = &epoch;
                            let barrier = &barrier;
                            let model = &model;
                            scope.spawn(move || -> Result<f64> {
                                barrier.wait();
                                let t = Instant::now();
                                let out = v.encode_text_cached_scoped(model, Some(epoch), text);
                                let ms = t.elapsed().as_secs_f64() * 1000.0;
                                ensure!(digest(&out) == *expected, "output mismatch");
                                Ok(ms)
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|h| h.join().map_err(|_| anyhow::anyhow!("worker panic"))?)
                        .collect()
                })?;
                wall.push(start.elapsed().as_secs_f64() * 1000.0);
                times.extend(results);
                let stats = v.text_cache_stats();
                ensure!(
                    stats.entries == if distinct { clients } else { 1 },
                    "entry count mismatch"
                );
                ensure!(
                    stats.hits + stats.misses == clients as u64,
                    "request accounting mismatch"
                );
                misses += stats.misses;
                hits += stats.hits;
            }
            times.sort_by(f64::total_cmp);
            wall.sort_by(f64::total_cmp);
            let n = times.len();
            rows.push(json!({"clients":clients,"distinct":distinct,"requests":n,"misses":misses,"hits":hits,"p50_ms":times[n/2],"p95_ms":times[((n as f64*0.95).ceil() as usize)-1],"median_batch_ms":wall[wall.len()/2]}));
        }
    }
    println!(
        "{}",
        json!({"research_only":true,"formal_qualification":false,"action_authorized":false,"source_snapshot":option_env!("ALR_SOURCE_SNAPSHOT"),"candidate_sha256":pin,"mode":args[1],"rows":rows})
    );
    Ok(())
}
