//! Cache E5-small embeddings strictly for development exports (`train`, `calibration`, `validation`).
//!
//! By construction, this binary only loads [`DevDatasetBundle`] / [`Assin2DevBundle`]
//! and stores ONLY `(id -> vector)` with zero labels, tagged by `split_sha256` and
//! `model_manifest_sha256` so cached embeddings can never introduce test labels into training.

use alr_models::external_datasets::DatasetStore;
use alr_semantic::encoder::EncodeMode;
use alr_semantic::{E5OnnxEncoder, ModelStore, SemanticEncoder};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::time::Instant;

#[derive(Serialize, Deserialize)]
struct EmbeddingCache {
    dataset_id: String,
    split_sha256: String,
    model_id: String,
    model_manifest_sha256: String,
    dimension: usize,
    vectors: BTreeMap<String, Vec<f32>>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dataset = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "banking77".to_string());
    let threads: usize = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(12);
    let batch_size = 64usize;

    let ds_store = DatasetStore::from_env();
    let model_store = ModelStore::from_env();
    let manifest = model_store.manifest("e5-small")?;
    let manifest_sha = manifest.compute_sha256();
    let encoder = E5OnnxEncoder::load(&model_store, "e5-small", threads)?;

    let t0 = Instant::now();
    let (split_sha, mut items): (String, Vec<(String, String, EncodeMode)>) = match dataset.as_str()
    {
        "assin2" => {
            let bundle = ds_store.load_dev_assin2_bundle()?;
            let mut rows = Vec::new();
            for p in bundle
                .train
                .iter()
                .chain(&bundle.calibration)
                .chain(&bundle.validation)
            {
                rows.push((
                    format!("{}:p", p.id),
                    p.premise.clone(),
                    EncodeMode::Passage,
                ));
                rows.push((
                    format!("{}:h", p.id),
                    p.hypothesis.clone(),
                    EncodeMode::Query,
                ));
            }
            (bundle.split_sha256, rows)
        }
        other => {
            let bundle = ds_store.load_dev_intent_bundle(other)?;
            let mut rows = Vec::new();
            for ex in bundle
                .train
                .iter()
                .chain(&bundle.calibration)
                .chain(&bundle.validation)
            {
                // Encode all utterances using query prefix consistently for intent similarity & linear probing.
                rows.push((ex.id.clone(), ex.text.clone(), EncodeMode::Query));
            }
            (bundle.split_sha256, rows)
        }
    };

    let cache_path = ds_store
        .dev_export_dir(&dataset)
        .join("e5_small_dev_cache.json");
    if cache_path.is_file() {
        if let Ok(raw) = std::fs::read_to_string(&cache_path) {
            if let Ok(existing) = serde_json::from_str::<EmbeddingCache>(&raw) {
                if existing.split_sha256 == split_sha
                    && existing.model_manifest_sha256 == manifest_sha
                    && existing.vectors.len() == items.len()
                {
                    println!(
                        "{dataset}: cache already verified ({} vectors, {:.1} MB)",
                        existing.vectors.len(),
                        raw.len() as f64 / (1024.0 * 1024.0)
                    );
                    return Ok(());
                }
            }
        }
    }

    // Sort by text length before batching so padding overhead is minimized (exact output identical!).
    items.sort_by_key(|(_, txt, _)| txt.len());
    let total = items.len();
    println!("encoding {dataset}: {total} dev items (batch={batch_size}, threads={threads})...");

    let mut vectors: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    for (idx, chunk) in items.chunks(batch_size).enumerate() {
        let mode = chunk[0].2;
        if chunk.iter().all(|(_, _, m)| *m == mode) {
            let texts: Vec<String> = chunk.iter().map(|(_, t, _)| t.clone()).collect();
            let vecs = encoder.encode_batch_mode(&texts, mode)?;
            for ((id, _, _), vec) in chunk.iter().zip(vecs) {
                vectors.insert(id.clone(), vec);
            }
        } else {
            for (id, text, m) in chunk {
                let vec = match m {
                    EncodeMode::Query => encoder.encode_query(text)?,
                    EncodeMode::Passage => encoder.encode_passage(text)?,
                };
                vectors.insert(id.clone(), vec);
            }
        }
        let done = ((idx + 1) * batch_size).min(total);
        if (idx + 1) % 25 == 0 || done == total {
            println!(
                "  {done}/{total} ({:.1}s elapsed)",
                t0.elapsed().as_secs_f64()
            );
        }
    }

    // Also encode taxonomy label texts (underscored name replaced with spaces) using Passage mode for B4 zero-shot.
    if dataset != "assin2" {
        let bundle = ds_store.load_dev_intent_bundle(&dataset)?;
        let taxonomy = bundle.taxonomy();
        let label_texts: Vec<String> = taxonomy.iter().map(|l| l.replace('_', " ")).collect();
        for chunk_idx in (0..taxonomy.len()).step_by(batch_size) {
            let end = (chunk_idx + batch_size).min(taxonomy.len());
            let vecs =
                encoder.encode_batch_mode(&label_texts[chunk_idx..end], EncodeMode::Passage)?;
            for (lbl, vec) in taxonomy[chunk_idx..end].iter().zip(vecs) {
                vectors.insert(format!("__label__:{lbl}"), vec);
            }
        }
    }

    let cache = EmbeddingCache {
        dataset_id: dataset.clone(),
        split_sha256: split_sha,
        model_id: encoder.model_id().to_string(),
        model_manifest_sha256: manifest_sha,
        dimension: encoder.dimension(),
        vectors,
    };
    let tmp = cache_path.with_extension("json.part");
    {
        let mut f = std::fs::File::create(&tmp)?;
        serde_json::to_writer(&mut f, &cache)?;
        f.flush()?;
    }
    std::fs::rename(&tmp, &cache_path)?;
    println!(
        "wrote {} ({:.1} MB) in {:.2}s",
        cache_path.display(),
        std::fs::metadata(&cache_path)?.len() as f64 / (1024.0 * 1024.0),
        t0.elapsed().as_secs_f64()
    );
    Ok(())
}
