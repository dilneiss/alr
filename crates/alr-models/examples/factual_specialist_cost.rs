//! In-process CPU microbenchmark; excludes serving, transport and startup.
use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v95::SemanticRuntimeMemoryMode;
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::{hint::black_box, time::Instant};

const PAIRS: &[(&str, &str)] = &[
    (
        "The inspector sealed container A17 after the inspection.",
        "The inspector sealed container A17.",
    ),
    (
        "The mechanic replaced the old filter but did not repair the motor.",
        "The mechanic repaired the motor.",
    ),
    (
        "The librarian catalogued manuscript B29.",
        "The librarian catalogued manuscript A17.",
    ),
    (
        "If the circuit is disconnected, the equipment will stop.",
        "The circuit is disconnected.",
    ),
    (
        "O técnico inspecionou o equipamento e registrou a manutenção.", // i18n-exempt: Portuguese factual-evaluation input fixture
        "O técnico registrou a manutenção.", // i18n-exempt: Portuguese factual-evaluation input fixture
    ),
    (
        "A equipe não autorizou a troca do componente.", // i18n-exempt: Portuguese factual-evaluation input fixture
        "A equipe autorizou a troca do componente.",
    ),
    (
        "A caixa B29 foi lacrada pelo responsável.", // i18n-exempt: Portuguese factual-evaluation input fixture
        "A caixa A17 foi lacrada pelo responsável.", // i18n-exempt: Portuguese factual-evaluation input fixture
    ),
    (
        "Talvez o relatório tenha sido assinado pela responsável.", // i18n-exempt: Portuguese factual-evaluation input fixture
        "O relatório foi assinado.", // i18n-exempt: Portuguese factual-evaluation input fixture
    ),
];

fn stats(mut values: Vec<f64>) -> Value {
    values.sort_by(f64::total_cmp);
    let at = |p: f64| values[((values.len() - 1) as f64 * p).ceil() as usize];
    json!({"samples":values.len(),"p50_us":at(0.50),"p95_us":at(0.95),"mean_us":values.iter().sum::<f64>()/values.len() as f64})
}

fn timed<T>(f: impl FnOnce() -> T, values: &mut Vec<f64>) {
    let start = Instant::now();
    let out = black_box(f());
    values.push(start.elapsed().as_secs_f64() * 1e6);
    drop(out);
}

fn run(path: &str, rounds: usize) -> Result<Value> {
    let raw = std::fs::read(path)?;
    let model = SemanticCompilerModel::from_bytes(&raw)?;
    let v = model
        .spec
        .v95
        .as_ref()
        .context("missing semantic representation")?;
    let mut modes = Vec::new();
    for mode in [
        SemanticRuntimeMemoryMode::F32Dequantized,
        SemanticRuntimeMemoryMode::Int8Compact,
    ] {
        v.set_runtime_memory_mode(mode);
        let matrix_bytes = v.runtime_dequant_ram_bytes();
        let encoded: Vec<_> = PAIRS
            .iter()
            .map(|(a, b)| (v.encode_text(&model, a), v.encode_text(&model, b)))
            .collect();
        let factual_projection_bytes: usize = encoded
            .iter()
            .map(|(a, b)| (a.factual_xa_vecs.len() + b.factual_xa_vecs.len()) * size_of::<f32>())
            .sum();
        let total_projection_bytes: usize = encoded
            .iter()
            .map(|(a, b)| {
                (a.xa_vecs.len()
                    + b.xa_vecs.len()
                    + a.noul_xa_vecs.len()
                    + b.noul_xa_vecs.len()
                    + a.factual_xa_vecs.len()
                    + b.factual_xa_vecs.len())
                    * size_of::<f32>()
            })
            .sum();
        for (a, b) in &encoded {
            black_box(v.factual_relation_probs(a, b));
            black_box(v.cross_attend_pair_noul_only(a, b));
        }
        let mut encode = Vec::new();
        let mut factual = Vec::new();
        let mut legacy = Vec::new();
        for i in 0..rounds {
            let (a, b) = PAIRS[i % PAIRS.len()];
            timed(|| v.encode_text(&model, black_box(a)), &mut encode);
            timed(|| v.encode_text(&model, black_box(b)), &mut encode);
            let (a, b) = &encoded[i % encoded.len()];
            if i % 2 == 0 {
                timed(|| v.factual_relation_probs(a, b), &mut factual);
                timed(|| v.cross_attend_pair_noul_only(a, b), &mut legacy);
            } else {
                timed(|| v.cross_attend_pair_noul_only(a, b), &mut legacy);
                timed(|| v.factual_relation_probs(a, b), &mut factual);
            }
        }
        modes.push(json!({"mode":format!("{mode:?}"),"dequantized_matrix_bytes":matrix_bytes,"sample_factual_projection_bytes":factual_projection_bytes,"sample_total_projection_bytes":total_projection_bytes,"encoded_texts":encoded.len()*2,"uncached_encoding":stats(encode),"factual_pair":stats(factual),"legacy_pair":stats(legacy)}));
    }
    Ok(
        json!({"artifact":path,"artifact_bytes":raw.len(),"model_weight_ram_bytes":model.weight_ram_bytes(),"modes":modes}),
    )
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(args.len() == 3, "expected base, specialist, and rounds");
    let rounds = args[2].parse::<usize>()?;
    anyhow::ensure!((8..=10000).contains(&rounds), "invalid rounds");
    let base = run(&args[0], rounds)?;
    let specialist = run(&args[1], rounds)?;
    serde_json::to_writer_pretty(
        std::io::stdout().lock(),
        &json!({"development_only":true,"formal_qualification":false,"scope":"single-process CPU; pre-encoded relation pairs; uncached text encoding; allocated weight/projection accounting, not RSS","base":base,"specialist":specialist}),
    )?;
    Ok(())
}
