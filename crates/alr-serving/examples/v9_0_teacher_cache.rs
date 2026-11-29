//! Offline Teacher Cache & Teacher Quality Evaluation (`R5`: `e5-small-int8` & `minilmv2-l6-mnli`).
//!
//! Strict dataset isolation:
//! - Extracts teacher lexicon vectors strictly from `models/semantic/e5-small/tokenizer.json`
//!   (domain-neutral XLM-R vocabulary) and `train` split tokens ONLY.
//! - Computes PCA projection basis (`384 -> 128`) cleanly via power iteration on centered
//!   embeddings.
//! - Evaluates R5 (`e5-small-int8` raw, `e5-small-int8` candidate-centered, and `minilmv2-l6-mnli`
//!   cross-encoder) on unseen `natural_splits.json` validation splits & `v9_bilingual_suite.jsonl`,
//!   recording `data/audit/v9/v9.0-teacher-quality.json`.

#[cfg(feature = "semantic")]
#[path = "common/mod.rs"]
mod common;

#[cfg(feature = "semantic")]
mod impl_mod {
    use super::common;
    use alr_models::intent_representation::fold_text;
    use alr_models::knowledge_artifact::now_iso8601;
    use alr_models::semantic_compiler::extract_text_features;
    use alr_semantic::encoder::{cosine, EncodeMode, EncoderOptions};
    use alr_semantic::{
        E5OnnxEncoder, EntailmentBackend, EntailmentLabel, ModelStore, NliOnnxBackend,
        SemanticEncoder,
    };
    use serde::{Deserialize, Serialize};
    use serde_json::{json, Value};
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;
    use std::time::Instant;

    const MAX_LEXICON_TOKENS: usize = 22_000;
    const PCA_COMPONENTS: usize = 128;

    #[derive(Debug, Deserialize)]
    struct NaturalSplits {
        banking77: DomainIntentSplit,
        clinc150: DomainIntentSplit,
        assin2: Assin2SplitMeta,
    }

    #[derive(Debug, Deserialize)]
    struct DomainIntentSplit {
        train_intents: Vec<String>,
        unseen_eval_intents: Vec<String>,
        excluded_val_ids: Vec<String>,
    }

    #[derive(Debug, Deserialize)]
    struct Assin2SplitMeta {
        excluded_val_ids: Vec<String>,
    }

    #[derive(Debug, Deserialize)]
    struct IntentRow {
        id: String,
        text: String,
        label: String,
        #[serde(default)]
        is_oos: bool,
    }

    #[derive(Debug, Deserialize)]
    struct AssinRow {
        id: String,
        premise: String,
        hypothesis: String,
        entailment: String,
    }

    #[derive(Debug, Deserialize)]
    struct SuiteRow {
        split: String,
        language: String,
        label: String,
        #[serde(default)]
        description: String,
        text: String,
    }

    #[derive(Debug, Deserialize)]
    struct DescPair {
        primary: String,
        #[allow(dead_code)]
        paraphrase: String,
    }

    #[derive(Debug, Serialize, Deserialize)]
    struct TeacherCachePayload {
        schema: u32,
        model_id: String,
        raw_dim: usize,
        pca_dim: usize,
        mean_384: Vec<f32>,
        pca_basis_128x384: Vec<f32>,
        vocab: Vec<String>,
        vocab_vecs_128: Vec<f32>,
    }

    fn read_jsonl<T: for<'de> Deserialize<'de>>(path: &str) -> Vec<T> {
        let raw = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
        raw.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("jsonl parse"))
            .collect()
    }

    fn extract_clean_tokenizer_words(limit: usize) -> Vec<(String, String)> {
        let raw = std::fs::read_to_string("models/semantic/e5-small/tokenizer.json")
            .expect("read e5-small tokenizer.json");
        let parsed: Value = serde_json::from_str(&raw).expect("parse tokenizer json");
        let vocab = parsed["model"]["vocab"].as_array().expect("vocab array");
        let mut word_ranked: Vec<(String, String, f64)> = Vec::new();
        let mut cont_ranked: Vec<(String, String, f64)> = Vec::new();
        let mut seen = BTreeSet::new();
        for item in vocab {
            let Some(piece) = item.get(0).and_then(|v| v.as_str()) else {
                continue;
            };
            let score = item.get(1).and_then(|v| v.as_f64()).unwrap_or(-20.0);
            let is_word_start = piece.starts_with('\u{2581}');
            let cleaned = piece.trim_start_matches('\u{2581}');
            let min_len = if is_word_start { 3 } else { 2 };
            if cleaned.len() < min_len || !cleaned.chars().all(|c| c.is_alphabetic()) {
                continue;
            }
            let surface = cleaned.to_lowercase();
            let folded = fold_text(&surface);
            if folded.len() >= min_len
                && folded.is_ascii()
                && folded.bytes().all(|b| b.is_ascii_lowercase())
            {
                if is_word_start {
                    if seen.insert(folded.clone()) {
                        word_ranked.push((folded, surface, score));
                    }
                } else {
                    let cont_key = format!("##{folded}");
                    if seen.insert(cont_key.clone()) {
                        cont_ranked.push((cont_key, surface, score));
                    }
                }
            }
        }
        word_ranked.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        cont_ranked.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        let cont_cap = (limit / 6).min(cont_ranked.len());
        let word_cap = limit.saturating_sub(cont_cap).min(word_ranked.len());
        word_ranked.truncate(word_cap);
        cont_ranked.truncate(cont_cap);
        word_ranked
            .into_iter()
            .chain(cont_ranked)
            .map(|(f, s, _)| (f, s))
            .collect()
    }

    fn collect_train_vocab(splits: &NaturalSplits) -> BTreeMap<String, String> {
        let mut words = BTreeMap::new();
        let mut add_text = |t: &str| {
            for raw in t.split(|c: char| !c.is_alphanumeric() && c != '\'') {
                let s = raw.trim_matches('\'').to_lowercase();
                let f = fold_text(&s);
                if f.len() >= 2 && f.chars().all(|c| c.is_alphanumeric()) {
                    words.entry(f).or_insert(s);
                }
            }
            let ext = extract_text_features(t);
            for u in ext.raw_units {
                if u.stem.len() >= 2 {
                    words.entry(u.stem.clone()).or_insert(u.stem);
                }
            }
        };

        let b_tr_set: BTreeSet<&str> = splits
            .banking77
            .train_intents
            .iter()
            .map(String::as_str)
            .collect();
        for r in read_jsonl::<IntentRow>("data/datasets/dev_export/banking77/train.jsonl") {
            if b_tr_set.contains(r.label.as_str()) {
                add_text(&r.text);
            }
        }
        let b_descs: BTreeMap<String, DescPair> = serde_json::from_str(
            &std::fs::read_to_string("data/eval/v9/banking77_descriptions.json").unwrap(),
        )
        .unwrap();
        for (lbl, pair) in b_descs {
            if b_tr_set.contains(lbl.as_str()) {
                add_text(&pair.primary);
            }
        }

        let c_tr_set: BTreeSet<&str> = splits
            .clinc150
            .train_intents
            .iter()
            .map(String::as_str)
            .collect();
        for r in read_jsonl::<IntentRow>("data/datasets/dev_export/clinc150/train.jsonl") {
            if c_tr_set.contains(r.label.as_str()) {
                add_text(&r.text);
            }
        }
        let c_descs: BTreeMap<String, DescPair> = serde_json::from_str(
            &std::fs::read_to_string("data/eval/v9/clinc150_descriptions.json").unwrap(),
        )
        .unwrap();
        for (lbl, pair) in c_descs {
            if c_tr_set.contains(lbl.as_str()) {
                add_text(&pair.primary);
            }
        }

        for r in read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/train.jsonl") {
            add_text(&r.premise);
            add_text(&r.hypothesis);
        }

        for r in read_jsonl::<SuiteRow>("data/eval/v9/v9_bilingual_suite.jsonl") {
            if r.split == "train" {
                add_text(&r.text);
                add_text(&r.description);
            }
        }
        words
    }

    fn compute_pca_power_iteration(
        vecs: &[Vec<f32>],
        raw_dim: usize,
        out_dim: usize,
    ) -> (Vec<f32>, Vec<f32>) {
        let n = vecs.len().max(1) as f32;
        let mut mean = vec![0.0f32; raw_dim];
        for v in vecs {
            for d in 0..raw_dim {
                mean[d] += v[d];
            }
        }
        for m in &mut mean {
            *m /= n;
        }

        let centered: Vec<Vec<f32>> = vecs
            .iter()
            .map(|v| (0..raw_dim).map(|d| v[d] - mean[d]).collect())
            .collect();

        // Compute covariance matrix C = X^T X (384 x 384 is tiny!).
        let mut cov = vec![0.0f64; raw_dim * raw_dim];
        for row in &centered {
            for i in 0..raw_dim {
                let xi = row[i] as f64;
                if xi == 0.0 {
                    continue;
                }
                let base = i * raw_dim;
                for j in i..raw_dim {
                    cov[base + j] += xi * (row[j] as f64);
                }
            }
        }
        for i in 0..raw_dim {
            for j in 0..i {
                cov[i * raw_dim + j] = cov[j * raw_dim + i];
            }
            for j in i..raw_dim {
                cov[i * raw_dim + j] /= n as f64;
            }
        }

        let mut basis = vec![0.0f32; out_dim * raw_dim];
        let mut unit_basis = vec![0.0f64; out_dim * raw_dim];
        for k in 0..out_dim {
            let mut u = vec![0.0f64; raw_dim];
            u[(k * 17 + 5) % raw_dim] = 1.0;
            for (idx, val) in u.iter_mut().enumerate() {
                *val += 0.05 * ((((idx + k * 31) % 7) as f64) - 3.0);
            }
            // Power iterations with Gram-Schmidt orthogonalization against unit eigenvectors.
            for _iter in 0..18 {
                for prev in 0..k {
                    let poff = prev * raw_dim;
                    let dot: f64 = u
                        .iter()
                        .enumerate()
                        .map(|(d, v)| *v * unit_basis[poff + d])
                        .sum();
                    for d in 0..raw_dim {
                        u[d] -= dot * unit_basis[poff + d];
                    }
                }
                let norm = u.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-12);
                for v in &mut u {
                    *v /= norm;
                }
                let mut next = vec![0.0f64; raw_dim];
                for (i, dst) in next.iter_mut().enumerate().take(raw_dim) {
                    let base = i * raw_dim;
                    let mut sum = 0.0;
                    for j in 0..raw_dim {
                        sum += cov[base + j] * u[j];
                    }
                    *dst = sum;
                }
                u = next;
            }
            for prev in 0..k {
                let poff = prev * raw_dim;
                let dot: f64 = u
                    .iter()
                    .enumerate()
                    .map(|(d, v)| *v * unit_basis[poff + d])
                    .sum();
                for d in 0..raw_dim {
                    u[d] -= dot * unit_basis[poff + d];
                }
            }
            let norm = u.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-12);
            let mut cu = vec![0.0f64; raw_dim];
            let off = k * raw_dim;
            for d in 0..raw_dim {
                unit_basis[off + d] = u[d] / norm;
            }
            for (i, dst) in cu.iter_mut().enumerate().take(raw_dim) {
                let base = i * raw_dim;
                let mut s = 0.0;
                for j in 0..raw_dim {
                    s += cov[base + j] * unit_basis[off + j];
                }
                *dst = s;
            }
            for d in 0..raw_dim {
                basis[off + d] = unit_basis[off + d] as f32;
            }
        }
        (mean, basis)
    }

    fn auc(positives: &[f64], negatives: &[f64]) -> f64 {
        if positives.is_empty() || negatives.is_empty() {
            return 0.5;
        }
        let mut wins = 0.0;
        for p in positives {
            for n in negatives {
                if p > n {
                    wins += 1.0;
                } else if (*p - *n).abs() < 1e-12 {
                    wins += 0.5;
                }
            }
        }
        wins / (positives.len() * negatives.len()) as f64
    }

    pub fn run() {
        let splits: NaturalSplits = serde_json::from_str(
            &std::fs::read_to_string("data/eval/v9/natural_splits.json").expect("natural_splits"),
        )
        .expect("parse splits");

        let store = ModelStore::from_env();
        let e5 = E5OnnxEncoder::load_with_options(
            &store,
            "e5-small-int8",
            EncoderOptions::new(4, 1, 64),
        )
        .expect("load e5-small-int8");
        let nli =
            NliOnnxBackend::load(&store, "minilmv2-l6-mnli", 4).expect("load minilmv2-l6-mnli");

        // 1. Build clean teacher lexicon + PCA cache strictly from tokenizer + train splits.
        // Keep order deterministic: train tokens first, then high-frequency XLM-R whole words,
        // then `##` continuation pieces (so truncation never evicts real whole words).
        let train_map = collect_train_vocab(&splits);
        let mut vocab: Vec<String> = Vec::with_capacity(MAX_LEXICON_TOKENS);
        let mut surfaces: Vec<String> = Vec::with_capacity(MAX_LEXICON_TOKENS);
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (folded, surface) in train_map {
            if vocab.len() >= MAX_LEXICON_TOKENS {
                break;
            }
            if seen.insert(folded.clone()) {
                vocab.push(folded);
                surfaces.push(surface);
            }
        }
        for (folded, surface) in extract_clean_tokenizer_words(MAX_LEXICON_TOKENS) {
            if vocab.len() >= MAX_LEXICON_TOKENS {
                break;
            }
            if seen.insert(folded.clone()) {
                vocab.push(folded);
                surfaces.push(surface);
            }
        }
        println!(
            "Encoding {} domain-neutral/train lexicon tokens via e5-small-int8...",
            vocab.len()
        );
        let t_enc0 = Instant::now();
        let mut all_raw_vecs = Vec::with_capacity(vocab.len());
        for chunk in surfaces.chunks(128) {
            let batch: Vec<String> = chunk.to_vec();
            let vecs = e5
                .encode_batch_mode(&batch, EncodeMode::Passage)
                .expect("encode lexicon chunk");
            all_raw_vecs.extend(vecs);
        }
        let encode_secs = t_enc0.elapsed().as_secs_f64();
        println!(
            "Encoded {} tokens in {:.2}s",
            all_raw_vecs.len(),
            encode_secs
        );

        let raw_dim = e5.dimension();
        let (mean_384, pca_basis) =
            compute_pca_power_iteration(&all_raw_vecs, raw_dim, PCA_COMPONENTS);
        let mut vocab_vecs_128 = Vec::with_capacity(vocab.len() * PCA_COMPONENTS);
        for v in &all_raw_vecs {
            let mut proj = vec![0.0f32; PCA_COMPONENTS];
            for (k, dst) in proj.iter_mut().enumerate().take(PCA_COMPONENTS) {
                let off = k * raw_dim;
                let mut sum = 0.0f32;
                for d in 0..raw_dim {
                    sum += pca_basis[off + d] * (v[d] - mean_384[d]);
                }
                *dst = sum;
            }
            let norm = proj.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
            for x in &mut proj {
                *x /= norm;
            }
            vocab_vecs_128.extend_from_slice(&proj);
        }

        let cache_dir = Path::new("data/datasets/dev_export/v9_cache");
        std::fs::create_dir_all(cache_dir).expect("create v9_cache");
        let cache_payload = TeacherCachePayload {
            schema: 1,
            model_id: e5.model_id().to_string(),
            raw_dim,
            pca_dim: PCA_COMPONENTS,
            mean_384: mean_384.clone(),
            pca_basis_128x384: pca_basis,
            vocab,
            vocab_vecs_128,
        };
        let cache_path = cache_dir.join("teacher_distill_cache.json");
        std::fs::write(
            &cache_path,
            serde_json::to_string(&cache_payload).expect("serialize cache"),
        )
        .expect("write teacher_distill_cache.json");

        // 2. Measure honest R5 teacher quality on unseen natural + v9 controlled benchmarks!
        let eval_natural = |ds_path: &str,
                            desc_path: &str,
                            unseen_labels: &[String],
                            excluded: &[String]|
         -> Value {
            let rows = read_jsonl::<IntentRow>(ds_path);
            let ex: BTreeSet<&str> = excluded.iter().map(String::as_str).collect();
            let u_set: BTreeSet<&str> = unseen_labels.iter().map(String::as_str).collect();
            let eval_rows: Vec<IntentRow> = rows
                .into_iter()
                .filter(|r| {
                    !r.is_oos && u_set.contains(r.label.as_str()) && !ex.contains(r.id.as_str())
                })
                .collect();
            let descs_map: BTreeMap<String, DescPair> =
                serde_json::from_str(&std::fs::read_to_string(desc_path).unwrap()).unwrap();
            let labels: Vec<String> = unseen_labels.to_vec();
            let descs: Vec<String> = labels
                .iter()
                .map(|l| descs_map[l].primary.clone())
                .collect();

            let q_texts: Vec<String> = eval_rows.iter().map(|r| r.text.clone()).collect();
            let mut q_vecs: Vec<Vec<f32>> = Vec::with_capacity(q_texts.len());
            for chunk in q_texts.chunks(64) {
                q_vecs.extend(e5.encode_batch_mode(chunk, EncodeMode::Query).unwrap());
            }
            let c_vecs = e5
                .encode_batch_mode(&descs, EncodeMode::Passage)
                .expect("encode cands");
            let mut c_mean = vec![0.0f32; raw_dim];
            for cv in &c_vecs {
                for d in 0..raw_dim {
                    c_mean[d] += cv[d] / c_vecs.len().max(1) as f32;
                }
            }
            let c_centered: Vec<Vec<f32>> = c_vecs
                .iter()
                .map(|cv| {
                    let mut v: Vec<f32> = (0..raw_dim).map(|d| cv[d] - c_mean[d]).collect();
                    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
                    for x in &mut v {
                        *x /= n;
                    }
                    v
                })
                .collect();

            let (mut raw_hits, mut cen_hits) = (0usize, 0usize);
            for (r, qv) in eval_rows.iter().zip(q_vecs.iter()) {
                let mut best_raw = (0usize, f32::NEG_INFINITY);
                let mut best_cen = (0usize, f32::NEG_INFINITY);
                for (i, cv) in c_vecs.iter().enumerate() {
                    let s = cosine(qv, cv);
                    if s > best_raw.1 {
                        best_raw = (i, s);
                    }
                    let sc = cosine(qv, &c_centered[i]);
                    if sc > best_cen.1 {
                        best_cen = (i, sc);
                    }
                }
                if labels[best_raw.0] == r.label {
                    raw_hits += 1;
                }
                if labels[best_cen.0] == r.label {
                    cen_hits += 1;
                }
            }
            json!({
                "rows": eval_rows.len(),
                "candidates": labels.len(),
                "e5_raw_accuracy": raw_hits as f64 / eval_rows.len().max(1) as f64,
                "e5_centered_accuracy": cen_hits as f64 / eval_rows.len().max(1) as f64,
            })
        };

        let b77_eval = eval_natural(
            "data/datasets/dev_export/banking77/validation.jsonl",
            "data/eval/v9/banking77_descriptions.json",
            &splits.banking77.unseen_eval_intents,
            &splits.banking77.excluded_val_ids,
        );
        let c150_eval = eval_natural(
            "data/datasets/dev_export/clinc150/validation.jsonl",
            "data/eval/v9/clinc150_descriptions.json",
            &splits.clinc150.unseen_eval_intents,
            &splits.clinc150.excluded_val_ids,
        );

        // ASSIN2 NLI + E5 verification on clean validation set.
        let as_ex: BTreeSet<&str> = splits
            .assin2
            .excluded_val_ids
            .iter()
            .map(String::as_str)
            .collect();
        let as_val: Vec<AssinRow> =
            read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/validation.jsonl")
                .into_iter()
                .filter(|r| !as_ex.contains(r.id.as_str()))
                .collect();
        let as_pairs: Vec<(String, String)> = as_val
            .iter()
            .map(|r| (r.premise.clone(), r.hypothesis.clone()))
            .collect();
        let mut nli_ent_pos = Vec::new();
        let mut nli_ent_neg = Vec::new();
        let mut nli_bin_ok = 0usize;
        for chunk in as_pairs.chunks(32).enumerate() {
            let res = nli.infer_batch(chunk.1).expect("nli assin2");
            for (offset, r) in res.into_iter().enumerate() {
                let row = &as_val[chunk.0 * 32 + offset];
                let score = r.probability(EntailmentLabel::Entailment);
                let pred_ent = r.label == EntailmentLabel::Entailment;
                let gold_ent = row.entailment == "entailment";
                if pred_ent == gold_ent {
                    nli_bin_ok += 1;
                }
                if gold_ent {
                    nli_ent_pos.push(score);
                } else {
                    nli_ent_neg.push(score);
                }
            }
        }

        // V9 controlled suite E5 ceiling
        let v9_suite = read_jsonl::<SuiteRow>("data/eval/v9/v9_bilingual_suite.jsonl");
        let mut v9_by_lang = BTreeMap::new();
        for lang in ["en", "pt-BR"] {
            let mut cand_map: BTreeMap<String, String> = BTreeMap::new();
            for r in &v9_suite {
                if r.language == lang && !r.description.is_empty() && r.label != "__missing__" {
                    cand_map
                        .entry(r.label.clone())
                        .or_insert_with(|| r.description.clone());
                }
            }
            let clabels: Vec<String> = cand_map.keys().cloned().collect();
            let cdescs: Vec<String> = clabels.iter().map(|k| cand_map[k].clone()).collect();
            let cvecs = e5.encode_batch_mode(&cdescs, EncodeMode::Passage).unwrap();
            let ev_rows: Vec<&SuiteRow> = v9_suite
                .iter()
                .filter(|r| r.split == "eval" && r.language == lang && r.label != "__missing__")
                .collect();
            let mut hits = 0usize;
            for r in &ev_rows {
                let qv = e5.encode_query(&r.text).unwrap();
                let mut best = (0usize, f32::NEG_INFINITY);
                for (i, cv) in cvecs.iter().enumerate() {
                    let s = cosine(&qv, cv);
                    if s > best.1 {
                        best = (i, s);
                    }
                }
                if clabels[best.0] == r.label {
                    hits += 1;
                }
            }
            v9_by_lang.insert(
                lang.to_string(),
                json!({
                    "rows": ev_rows.len(),
                    "candidates": clabels.len(),
                    "e5_raw_accuracy": hits as f64 / ev_rows.len().max(1) as f64,
                }),
            );
        }

        let report = json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "provenance": common::capture(
                "cargo run -p alr-serving --release --features semantic --example v9_0_teacher_cache",
                "e5-small-int8 + minilmv2-l6-mnli (local verified ONNX)",
                as_val.len(),
            ),
            "external_http_llm_teacher": {
                "executed": false,
                "status": "blocked_no_credentials_offline_environment",
            },
            "teacher_distill_cache": {
                "path": cache_path.to_string_lossy(),
                "vocab_count": cache_payload.vocab.len(),
                "raw_dim": raw_dim,
                "pca_dim": PCA_COMPONENTS,
                "encode_seconds": encode_secs,
            },
            "teacher_ceilings": {
                "banking77_unseen15": b77_eval,
                "clinc150_unseen2domains": c150_eval,
                "assin2_clean_validation_nli": {
                    "rows": as_val.len(),
                    "binary_accuracy": nli_bin_ok as f64 / as_val.len().max(1) as f64,
                    "entailment_auc": auc(&nli_ent_pos, &nli_ent_neg),
                },
                "v9_controlled_covered": v9_by_lang,
            },
        });
        std::fs::write(
            "data/audit/v9/v9.0-teacher-quality.json",
            serde_json::to_string_pretty(&report).unwrap(),
        )
        .expect("write v9.0-teacher-quality.json");
        println!(
            "Teacher ceilings -> b77_unseen15={}, clinc_unseen={}, assin2_nli_acc={:.2}%",
            b77_eval["e5_raw_accuracy"],
            c150_eval["e5_raw_accuracy"],
            nli_bin_ok as f64 / as_val.len().max(1) as f64 * 100.0
        );
    }
}

#[cfg(feature = "semantic")]
fn main() {
    impl_mod::run();
}

#[cfg(not(feature = "semantic"))]
fn main() {
    eprintln!("v9_0_teacher_cache requires `--features semantic`");
}
