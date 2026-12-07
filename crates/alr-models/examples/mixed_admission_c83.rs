//! Offline concurrent semantic inference benchmark. No HTTP or activation authority.
use alr_models::{
    cache_policy::DecisionCacheEpoch,
    knowledge_artifact::{read_artifact_bounded, sha256_hex},
    semantic_compiler::SemanticCompilerModel,
    semantic_v95::{EncodedTextV95, SemanticRuntimeMemoryMode},
};
use anyhow::{ensure, Context, Result};
use serde_json::json;
use std::{sync::Arc, time::Instant};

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
        "A porta da oficina permanece fechada depois da vistoria",
        "A porta da oficina esta aberta",
    ),
    (
        "O vaso verde esta sobre a bancada de madeira",
        "O vaso e verde",
    ),
    (
        "Talvez o carteiro volte antes do almoco",
        "O carteiro ja voltou",
    ),
    (
        "A professora entregou os livros aos alunos pela manha",
        "Os alunos receberam livros",
    ),
    (
        "Nenhuma luminaria do corredor esta funcionando",
        "As luminarias do corredor estao acesas",
    ),
    (
        "A caixa de ferramentas esta ao lado da janela",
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

#[derive(Default)]
struct Outcome {
    rejected: bool,
    expired_queue: bool,
    expired_running: bool,
    hot: bool,
    queue_ms: f64,
    service_ms: f64,
    latency_ms: f64,
    lag_ms: f64,
}
fn percentile(mut xs: Vec<f64>, p: f64) -> Option<f64> {
    xs.sort_by(f64::total_cmp);
    if xs.is_empty() {
        None
    } else {
        Some(xs[((xs.len() as f64 * p).ceil() as usize) - 1])
    }
}
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    use std::time::Duration;
    use tokio::sync::Semaphore;
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(args.len() == 3, "artifact mode round");
    let round: usize = args[2].parse()?;
    ensure!(round < 3, "round bound");
    let raw = read_artifact_bounded(std::path::Path::new(&args[0]), 64 * 1024 * 1024)?;
    let pin = sha256_hex(&raw);
    let model = Arc::new(SemanticCompilerModel::from_bytes(&raw)?);
    drop(raw);
    let v = model.spec.v95.as_ref().context("missing encoder")?;
    v.set_runtime_memory_mode(match args[1].as_str() {
        "f32" => SemanticRuntimeMemoryMode::F32Dequantized,
        "int8" => SemanticRuntimeMemoryMode::Int8Compact,
        _ => anyhow::bail!("mode"),
    });
    let scopes = Arc::new(
        (0..4)
            .map(|i| DecisionCacheEpoch {
                tenant_id: format!("fixture-{}", i % 2),
                model_digest: pin.clone(),
                adapter_generation: (i / 2) as u64,
                revocation_epoch: (i / 2) as u64,
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    );
    let mut gold = Vec::new();
    for (p, h) in PAIRS {
        let a = v.encode_text(&model, p);
        let b = v.encode_text(&model, h);
        let probs = v.factual_relation_probs(&a, &b);
        ensure!(probs.iter().all(|p| p.is_finite()), "nonfinite");
        gold.push((digest(&a), digest(&b), probs.map(f64::to_bits)));
    }
    let gold = Arc::new(gold);
    let mut rows = Vec::new();
    for burst in [1usize, 16, 32] {
        let mut caps = vec![32usize, 16, 8, 4];
        caps.rotate_left(round);
        if round == 1 {
            caps.reverse();
        }
        for cap in caps {
            v.clear_text_cache();
            for ep in scopes.iter() {
                for (p, h) in PAIRS {
                    let _ = v.encode_text_cached_scoped(&model, Some(ep), p);
                    let _ = v.encode_text_cached_scoped(&model, Some(ep), h);
                }
            }
            v.reset_text_cache_stats();
            let transport = Arc::new(Semaphore::new(32));
            let cpu = Arc::new(Semaphore::new(cap));
            let origin = tokio::time::Instant::now() + Duration::from_millis(10);
            let mut handles = Vec::new();
            let count = if burst == 1 { 64 } else { 256 };
            for i in 0..count {
                let due = origin
                    + Duration::from_millis((i / burst) as u64 * if burst == 1 { 20 } else { 10 });
                // The standalone driver runs on the main thread, separate
                // from the Tokio workers. Yield pacing avoids the coarse
                // Windows timer batching observed in the first experiment.
                while tokio::time::Instant::now() < due {
                    std::thread::yield_now();
                }
                let arrival = tokio::time::Instant::now();
                let deadline = due + Duration::from_millis(40);
                let hot = i % 4 != 0;
                let admission = transport.clone().try_acquire_owned();
                let cpu = cpu.clone();
                let model = model.clone();
                let scopes = scopes.clone();
                let gold = gold.clone();
                handles.push(tokio::spawn(async move {
                    let mut o = Outcome {
                        hot,
                        lag_ms: arrival.saturating_duration_since(due).as_secs_f64() * 1000.0,
                        ..Default::default()
                    };
                    let Ok(admission) = admission else {
                        o.rejected = true;
                        return Ok::<_, anyhow::Error>(o);
                    };
                    let Ok(Ok(worker)) =
                        tokio::time::timeout_at(deadline, cpu.acquire_owned()).await
                    else {
                        o.expired_queue = true;
                        return Ok(o);
                    };
                    tokio::task::spawn_blocking(move || {
                        let (_admission, _worker) = (admission, worker);
                        let start = tokio::time::Instant::now();
                        o.queue_ms =
                            start.saturating_duration_since(arrival).as_secs_f64() * 1000.0;
                        if start >= deadline {
                            o.expired_queue = true;
                            return Ok(o);
                        }
                        let v = model.spec.v95.as_ref().unwrap();
                        let idx = i % PAIRS.len();
                        let (p, h) = PAIRS[idx];
                        let ep = &scopes[(i / PAIRS.len()) % scopes.len()];
                        let t = Instant::now();
                        let (a, b) = if hot {
                            (
                                v.encode_text_cached_scoped(&model, Some(ep), p),
                                v.encode_text_cached_scoped(&model, Some(ep), h),
                            )
                        } else {
                            (
                                Arc::new(v.encode_text(&model, p)),
                                Arc::new(v.encode_text(&model, h)),
                            )
                        };
                        let probs = v.factual_relation_probs(&a, &b);
                        o.service_ms = t.elapsed().as_secs_f64() * 1000.0;
                        let end = tokio::time::Instant::now();
                        o.latency_ms = end.saturating_duration_since(due).as_secs_f64() * 1000.0;
                        o.expired_running = end >= deadline;
                        ensure!(
                            digest(&a) == gold[idx].0
                                && digest(&b) == gold[idx].1
                                && probs.map(f64::to_bits) == gold[idx].2,
                            "output mismatch"
                        );
                        Ok(o)
                    })
                    .await?
                }));
            }
            let mut outcomes = Vec::new();
            for h in handles {
                outcomes.push(h.await??);
            }
            let wall = tokio::time::Instant::now()
                .saturating_duration_since(origin)
                .as_secs_f64();
            let rejected = outcomes.iter().filter(|o| o.rejected).count();
            let expired_queue = outcomes.iter().filter(|o| o.expired_queue).count();
            let expired_running = outcomes.iter().filter(|o| o.expired_running).count();
            let verified: Vec<_> = outcomes
                .iter()
                .filter(|o| !o.rejected && !o.expired_queue)
                .collect();
            let completed = verified.len() - expired_running;
            let hot = verified.iter().filter(|o| o.hot).count();
            let cache = v.text_cache_stats();
            ensure!(
                cache.misses == 0 && cache.hits == 2 * hot as u64,
                "cache invariant"
            );
            ensure!(
                count == rejected + expired_queue + expired_running + completed
                    && transport.available_permits() == 32
                    && cpu.available_permits() == cap,
                "accounting invariant"
            );
            let ok: Vec<_> = verified.iter().filter(|o| !o.expired_running).collect();
            rows.push(json!({"burst":burst,"cap":cap,"offered":count,"rejected":rejected,"expired_queue":expired_queue,"expired_running":expired_running,"completed":completed,"verified":verified.len(),"hot_verified":hot,"cache":cache,"completed_rps":completed as f64/wall,"queue_p95_ms":percentile(verified.iter().map(|o|o.queue_ms).collect(),0.95),"latency_p50_ms":percentile(ok.iter().map(|o|o.latency_ms).collect(),0.5),"latency_p95_ms":percentile(ok.iter().map(|o|o.latency_ms).collect(),0.95),"hot_p95_ms":percentile(ok.iter().filter(|o|o.hot).map(|o|o.latency_ms).collect(),0.95),"cold_p95_ms":percentile(ok.iter().filter(|o|!o.hot).map(|o|o.latency_ms).collect(),0.95),"service_p95_ms":percentile(verified.iter().map(|o|o.service_ms).collect(),0.95),"offer_lag_p95_ms":percentile(outcomes.iter().map(|o|o.lag_ms).collect(),0.95)}));
        }
    }
    println!(
        "{}",
        json!({"research_only":true,"formal_qualification":false,"action_authorized":false,"source_snapshot":option_env!("ALR_SOURCE_SNAPSHOT"),"candidate_sha256":pin,"mode":args[1],"round":round,"pacing":"yield_driver","fixture_sha256":sha256_hex(&serde_json::to_vec(&PAIRS)?),"rows":rows})
    );
    Ok(())
}
