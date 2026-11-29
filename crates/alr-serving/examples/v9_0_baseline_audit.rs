//! V9.0 Phase A Baseline Reproduction & Root-Cause Failure Taxonomy Audit.
//!
//! Reproduces V8.4-V8.9 intelligence baselines without modifying any historical
//! files, audits every `DynamicChoice` and `CompactVerifier` failure on
//! `data/eval/v8.6/bilingual_suite.jsonl`, and measures local ONNX teacher
//! ceilings (`e5-small-int8`, `minilmv2-l6-mnli`) when built with `--features semantic`.

#[path = "common/mod.rs"]
mod common;

use alr_models::compact_verifier::{
    pair_features_with, CompactVerifier, LabelledPair, SampleWeighting, VerifierFeatureSet,
    VerifierTrainConfig,
};
use alr_models::dynamic_choice::{self, Candidate, DynamicChoiceOptions};
use alr_models::intent_representation::{extract_intent_representation, IntentPolarity};
use alr_models::knowledge_artifact::{now_iso8601, sha256_hex};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

const SUITE_PATH: &str = "data/eval/v8.6/bilingual_suite.jsonl";
const OUT_PATH: &str = "data/audit/v9/v9.0-baseline.json";

#[derive(Debug, Clone, Deserialize)]
struct SuiteRow {
    id: String,
    split: String,
    language: String,
    level: String,
    family: String,
    label: String,
    #[serde(default)]
    description: String,
    text: String,
    #[serde(default)]
    phenomena: Vec<String>,
}

fn load_suite() -> Vec<SuiteRow> {
    let raw = std::fs::read_to_string(SUITE_PATH).expect("bilingual_suite.jsonl");
    raw.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("parse suite row"))
        .collect()
}

fn seen_families(rows: &[SuiteRow]) -> BTreeSet<String> {
    rows.iter()
        .filter(|r| r.split == "train")
        .map(|r| r.family.clone())
        .collect()
}

fn description_of(rows: &[SuiteRow], family: &str, language: &str) -> Option<String> {
    rows.iter()
        .find(|r| r.family == family && r.language == language && !r.description.is_empty())
        .map(|r| r.description.clone())
}

fn build_training_pairs(rows: &[SuiteRow], families: &BTreeSet<String>) -> Vec<LabelledPair> {
    let family_list: Vec<String> = families.iter().cloned().collect();
    let mut pairs = Vec::new();
    for row in rows.iter().filter(|r| r.split == "train") {
        if row.description.is_empty() {
            continue;
        }
        pairs.push(LabelledPair {
            query: row.text.clone(),
            candidate: row.description.clone(),
            positive: true,
        });
        for (offset, other) in family_list.iter().enumerate() {
            if other == &row.family || offset % 4 != 0 {
                continue;
            }
            if let Some(description) = description_of(rows, other, &row.language) {
                pairs.push(LabelledPair {
                    query: row.text.clone(),
                    candidate: description,
                    positive: false,
                });
            }
        }
    }
    pairs
}

fn train_verifier(
    pairs: &[LabelledPair],
    weighting: SampleWeighting,
    feature_set: VerifierFeatureSet,
) -> CompactVerifier {
    CompactVerifier::train(
        pairs,
        &VerifierTrainConfig {
            sample_weighting: weighting,
            feature_set,
            ..VerifierTrainConfig::default()
        },
    )
    .expect("train verifier")
}

fn auc(positives: &[f64], negatives: &[f64]) -> f64 {
    if positives.is_empty() || negatives.is_empty() {
        return 0.5;
    }
    let mut wins = 0.0;
    for pos in positives {
        for neg in negatives {
            if pos > neg {
                wins += 1.0;
            } else if (*pos - *neg).abs() < 1e-12 {
                wins += 0.5;
            }
        }
    }
    wins / (positives.len() * negatives.len()) as f64
}

#[derive(Default, Clone)]
struct EvalBreakdown {
    covered: usize,
    covered_correct: usize,
    covered_abstained: usize,
    covered_wrong_choice: usize,
    uncovered: usize,
    uncovered_abstained: usize,
    by_level: BTreeMap<String, (usize, usize, usize)>,
    by_phenomenon: BTreeMap<String, (usize, usize, usize)>,
    taxonomy: BTreeMap<String, usize>,
    examples: BTreeMap<String, Vec<Value>>,
}

impl EvalBreakdown {
    fn record_taxonomy(&mut self, category: &str, sample: Value) {
        *self.taxonomy.entry(category.to_string()).or_default() += 1;
        let list = self.examples.entry(category.to_string()).or_default();
        if list.len() < 4 {
            list.push(sample);
        }
    }

    fn to_json(&self) -> Value {
        let levels = self
            .by_level
            .iter()
            .map(|(k, (tot, cor, abs))| {
                (
                    k.clone(),
                    json!({
                        "rows": tot,
                        "correct": cor,
                        "abstained": abs,
                        "accuracy": *cor as f64 / (*tot).max(1) as f64,
                    }),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let phenomena = self
            .by_phenomenon
            .iter()
            .map(|(k, (tot, cor, abs))| {
                (
                    k.clone(),
                    json!({
                        "rows": tot,
                        "correct": cor,
                        "abstained": abs,
                        "accuracy": *cor as f64 / (*tot).max(1) as f64,
                    }),
                )
            })
            .collect::<BTreeMap<_, _>>();
        json!({
            "covered_rows": self.covered,
            "covered_accuracy": self.covered_correct as f64 / self.covered.max(1) as f64,
            "covered_correct": self.covered_correct,
            "covered_abstained": self.covered_abstained,
            "covered_wrong_choice": self.covered_wrong_choice,
            "uncovered_rows": self.uncovered,
            "uncovered_abstained": self.uncovered_abstained,
            "uncovered_abstention_rate": self.uncovered_abstained as f64 / self.uncovered.max(1) as f64,
            "by_level": levels,
            "by_phenomenon": phenomena,
            "error_taxonomy_counts": self.taxonomy,
            "error_taxonomy_examples": self.examples,
        })
    }
}

fn evaluate_dynamic_choice_with_taxonomy(
    rows: &[SuiteRow],
    families: &BTreeSet<String>,
    language: &str,
    verifier: Option<&CompactVerifier>,
) -> (EvalBreakdown, Vec<f64>) {
    let options = DynamicChoiceOptions::default();
    let eval_rows: Vec<&SuiteRow> = rows
        .iter()
        .filter(|r| r.split == "eval" && r.language == language)
        .collect();
    let mut out = EvalBreakdown::default();
    let mut latencies_us = Vec::with_capacity(eval_rows.len());

    let candidates: Vec<Candidate> = families
        .iter()
        .filter_map(|family| {
            description_of(rows, family, language).map(|desc| Candidate::new(family, &desc))
        })
        .collect();

    for row in eval_rows {
        let t0 = Instant::now();
        let res = dynamic_choice::decide(&row.text, &candidates, verifier, &options);
        latencies_us.push(t0.elapsed().as_secs_f64() * 1e6);

        let covered = families.contains(&row.label);
        if !covered {
            out.uncovered += 1;
            if res.abstained {
                out.uncovered_abstained += 1;
            }
            let lvl = out.by_level.entry(row.level.clone()).or_default();
            lvl.0 += 1;
            if res.abstained {
                lvl.2 += 1;
            }
            continue;
        }

        out.covered += 1;
        let correct = !res.abstained && res.choice.as_deref() == Some(row.label.as_str());
        let lvl = out.by_level.entry(row.level.clone()).or_default();
        lvl.0 += 1;
        if correct {
            lvl.1 += 1;
            out.covered_correct += 1;
        } else if res.abstained {
            lvl.2 += 1;
            out.covered_abstained += 1;
        } else {
            out.covered_wrong_choice += 1;
        }
        for ph in &row.phenomena {
            let slot = out.by_phenomenon.entry(ph.clone()).or_default();
            slot.0 += 1;
            if correct {
                slot.1 += 1;
            } else if res.abstained {
                slot.2 += 1;
            }
        }

        if !correct {
            let gold_ranked = res.ranking.iter().find(|c| c.label == row.label);
            let gold_rank_pos = res
                .ranking
                .iter()
                .position(|c| c.label == row.label)
                .map(|i| i + 1);
            let best = res.ranking.first();
            let gold_align = gold_ranked.map(|c| c.alignment).unwrap_or(0.0);
            let gold_matched = gold_ranked.map(|c| c.matched.len()).unwrap_or(0);
            let best_align = best.map(|c| c.alignment).unwrap_or(0.0);
            let gold_ver = gold_ranked.and_then(|c| c.verifier);
            let top_ver_label = verifier.and_then(|_| {
                res.ranking
                    .iter()
                    .max_by(|a, b| {
                        a.verifier
                            .unwrap_or(0.0)
                            .total_cmp(&b.verifier.unwrap_or(0.0))
                    })
                    .map(|c| c.label.clone())
            });
            let repr = extract_intent_representation(&row.text);

            let category = if res.abstained {
                if verifier.is_some()
                    && best_align < options.min_alignment
                    && top_ver_label.as_deref() == Some(row.label.as_str())
                {
                    "verifier_alignment_gate_override_lock"
                } else if gold_matched == 0 && gold_align < options.min_alignment {
                    "zero_lexical_paraphrase_abstention"
                } else if res.ambiguous {
                    "ambiguous_tie_or_margin_abstention"
                } else {
                    "weak_lexical_below_alignment_gate"
                }
            } else if repr.polarity == IntentPolarity::ActionNegated
                || row.level == "A"
                || row.phenomena.iter().any(|p| p.contains("negation"))
            {
                "negation_polarity_or_adversarial_confusion"
            } else {
                "distractor_lexical_or_concept_collision"
            };

            out.record_taxonomy(
                category,
                json!({
                    "id": row.id,
                    "level": row.level,
                    "phenomena": row.phenomena,
                    "text": row.text,
                    "expected": row.label,
                    "predicted": res.choice,
                    "abstained": res.abstained,
                    "reason": res.reason,
                    "best_alignment": best_align,
                    "gold_alignment": gold_align,
                    "gold_rank": gold_rank_pos,
                    "gold_matched_tokens": gold_ranked.map(|c| c.matched.clone()).unwrap_or_default(),
                    "gold_verifier_score": gold_ver,
                }),
            );
        }
    }

    (out, latencies_us)
}

fn measure_verifier_ranking(
    rows: &[SuiteRow],
    families: &BTreeSet<String>,
    verifier: &CompactVerifier,
) -> Value {
    let mut positives = Vec::new();
    let mut negatives = Vec::new();
    let mut top1_hits = 0usize;
    let mut total = 0usize;
    let mut zero_overlap_total = 0usize;
    let mut zero_overlap_hits = 0usize;

    for row in rows
        .iter()
        .filter(|r| r.split == "eval" && families.contains(&r.label))
    {
        let mut best: Option<(String, f64)> = None;
        let mut gold_has_overlap = true;
        for fam in families {
            if let Some(desc) = description_of(rows, fam, &row.language) {
                let s = verifier.score(&row.text, &desc);
                if fam == &row.family {
                    positives.push(s);
                    let feats = pair_features_with(&row.text, &desc, verifier.spec.feature_set);
                    let _ = feats;
                    let q_toks: BTreeSet<String> = alr_models::compact_verifier::tokens(&row.text)
                        .into_iter()
                        .collect();
                    let c_toks: BTreeSet<String> = alr_models::compact_verifier::tokens(&desc)
                        .into_iter()
                        .collect();
                    gold_has_overlap = !q_toks.is_disjoint(&c_toks);
                } else {
                    negatives.push(s);
                }
                if best.as_ref().map(|(_, v)| s > *v).unwrap_or(true) {
                    best = Some((fam.clone(), s));
                }
            }
        }
        total += 1;
        let hit = best.map(|(f, _)| f == row.family).unwrap_or(false);
        if hit {
            top1_hits += 1;
        }
        if !gold_has_overlap {
            zero_overlap_total += 1;
            if hit {
                zero_overlap_hits += 1;
            }
        }
    }

    json!({
        "rows": total,
        "top1_accuracy": top1_hits as f64 / total.max(1) as f64,
        "auc": auc(&positives, &negatives),
        "positive_mean": positives.iter().sum::<f64>() / positives.len().max(1) as f64,
        "negative_mean": negatives.iter().sum::<f64>() / negatives.len().max(1) as f64,
        "zero_surface_overlap_rows": zero_overlap_total,
        "zero_surface_overlap_top1": zero_overlap_hits as f64 / zero_overlap_total.max(1) as f64,
    })
}

#[cfg(feature = "semantic")]
fn measure_onnx_teachers(rows: &[SuiteRow], families: &BTreeSet<String>) -> Value {
    use alr_semantic::encoder::cosine;
    use alr_semantic::{
        E5OnnxEncoder, EntailmentBackend, EntailmentLabel, ModelStore, NliOnnxBackend,
    };

    let store = ModelStore::from_env();
    let e5 = E5OnnxEncoder::load(&store, "e5-small-int8", 4).expect("e5-small-int8");
    let nli = NliOnnxBackend::load(&store, "minilmv2-l6-mnli", 4).expect("minilmv2-l6-mnli");

    let mut e5_lang = BTreeMap::new();
    let mut nli_lang = BTreeMap::new();
    let mut e5_latencies_ms = Vec::new();
    let mut nli_latencies_ms = Vec::new();

    for lang in ["en", "pt-BR"] {
        let fam_list: Vec<String> = families.iter().cloned().collect();
        let descs: Vec<String> = fam_list
            .iter()
            .filter_map(|f| description_of(rows, f, lang))
            .collect();
        let cand_vecs = e5
            .encode_batch_mode(&descs, alr_semantic::encoder::EncodeMode::Passage)
            .expect("encode passages");

        let eval_rows: Vec<&SuiteRow> = rows
            .iter()
            .filter(|r| r.split == "eval" && r.language == lang && families.contains(&r.label))
            .collect();
        let mut e5_hits = 0usize;
        let mut e5_top1_sims = Vec::new();
        let mut e5_uncovered_sims = Vec::new();
        let mut nli_hits = 0usize;

        let mut e5_by_level: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let mut nli_by_level: BTreeMap<String, (usize, usize)> = BTreeMap::new();

        for row in &eval_rows {
            let t0 = Instant::now();
            let qvec = e5.encode_query(&row.text).expect("encode query");
            e5_latencies_ms.push(t0.elapsed().as_secs_f64() * 1e3);
            let mut best_idx = 0usize;
            let mut best_sim = f32::NEG_INFINITY;
            for (idx, cvec) in cand_vecs.iter().enumerate() {
                let sim = cosine(&qvec, cvec);
                if sim > best_sim {
                    best_sim = sim;
                    best_idx = idx;
                }
            }
            e5_top1_sims.push(best_sim as f64);
            let e5_ok = fam_list[best_idx] == row.label;
            if e5_ok {
                e5_hits += 1;
            }
            let e_lvl = e5_by_level.entry(row.level.clone()).or_default();
            e_lvl.0 += 1;
            if e5_ok {
                e_lvl.1 += 1;
            }

            let t1 = Instant::now();
            let pairs: Vec<(String, String)> = descs
                .iter()
                .map(|d| (row.text.clone(), d.clone()))
                .collect();
            let nli_res = nli.infer_batch(&pairs).expect("nli batch");
            nli_latencies_ms.push(t1.elapsed().as_secs_f64() * 1e3);
            let mut best_nli_idx = 0usize;
            let mut best_nli_score = f64::NEG_INFINITY;
            for (idx, r) in nli_res.iter().enumerate() {
                let p_ent = r.probability(EntailmentLabel::Entailment);
                let p_con = r.probability(EntailmentLabel::Contradiction);
                let score = p_ent - p_con;
                if score > best_nli_score {
                    best_nli_score = score;
                    best_nli_idx = idx;
                }
            }
            let nli_ok = fam_list[best_nli_idx] == row.label;
            if nli_ok {
                nli_hits += 1;
            }
            let n_lvl = nli_by_level.entry(row.level.clone()).or_default();
            n_lvl.0 += 1;
            if nli_ok {
                n_lvl.1 += 1;
            }
        }

        // Uncovered similarity distribution (G6+G7).
        for row in rows
            .iter()
            .filter(|r| r.split == "eval" && r.language == lang && !families.contains(&r.label))
        {
            let qvec = e5.encode_query(&row.text).expect("encode uncovered query");
            let max_sim = cand_vecs
                .iter()
                .map(|cv| cosine(&qvec, cv) as f64)
                .fold(f64::NEG_INFINITY, f64::max);
            e5_uncovered_sims.push(max_sim);
        }

        e5_lang.insert(
            lang.to_string(),
            json!({
                "covered_rows": eval_rows.len(),
                "top1_accuracy": e5_hits as f64 / eval_rows.len().max(1) as f64,
                "mean_top1_sim": e5_top1_sims.iter().sum::<f64>() / e5_top1_sims.len().max(1) as f64,
                "uncovered_mean_max_sim": if e5_uncovered_sims.is_empty() { 0.0 } else { e5_uncovered_sims.iter().sum::<f64>() / e5_uncovered_sims.len() as f64 },
                "by_level": e5_by_level.into_iter().map(|(l,(t,c))| (l, json!({"rows": t, "correct": c, "accuracy": c as f64 / t.max(1) as f64}))).collect::<BTreeMap<_,_>>(),
            }),
        );
        nli_lang.insert(
            lang.to_string(),
            json!({
                "covered_rows": eval_rows.len(),
                "top1_accuracy": nli_hits as f64 / eval_rows.len().max(1) as f64,
                "by_level": nli_by_level.into_iter().map(|(l,(t,c))| (l, json!({"rows": t, "correct": c, "accuracy": c as f64 / t.max(1) as f64}))).collect::<BTreeMap<_,_>>(),
            }),
        );
    }

    e5_latencies_ms.sort_by(|a, b| a.total_cmp(b));
    nli_latencies_ms.sort_by(|a, b| a.total_cmp(b));
    json!({
        "available": true,
        "e5_small_int8": {
            "per_language": e5_lang,
            "query_encode_p50_ms": e5_latencies_ms[e5_latencies_ms.len() / 2],
        },
        "minilmv2_l6_mnli": {
            "per_language": nli_lang,
            "batch_18_p50_ms": nli_latencies_ms[nli_latencies_ms.len() / 2],
        }
    })
}

#[cfg(not(feature = "semantic"))]
fn measure_onnx_teachers(_rows: &[SuiteRow], _families: &BTreeSet<String>) -> Value {
    json!({
        "available": false,
        "note": "Build with --features semantic to measure local ONNX teacher baselines"
    })
}

fn check_historical_files() -> Value {
    let paths = [
        "data/audit/v8/v8.6-dynamic-choice.json",
        "data/audit/v8/v8.6-generalization.json",
        "data/audit/v8/v8.6-dynamic-score.json",
        "data/audit/v8/v8.7-verifier-diagnosis.json",
        "data/audit/v8/v8.5-matched-learning.json",
        "data/audit/v8/v8.4-open-world.json",
        "data/audit/v8/v8.9-regression.json",
        "models/frozen/v8.9/MANIFEST.json",
        "target/v89-frozen/alr-serve-minimal.exe",
        "target/v89-frozen/alr-serve-semantic.exe",
    ];
    let mut out = BTreeMap::new();
    for path in paths {
        if let Ok(bytes) = std::fs::read(path) {
            out.insert(
                path.to_string(),
                json!({
                    "present": true,
                    "bytes": bytes.len(),
                    "sha256": sha256_hex(&bytes),
                }),
            );
        } else {
            out.insert(path.to_string(), json!({ "present": false }));
        }
    }
    Value::Object(out.into_iter().collect())
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((p / 100.0) * (sorted.len() - 1) as f64).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn main() {
    let rows = load_suite();
    let families = seen_families(&rows);
    let pairs = build_training_pairs(&rows, &families);

    let legacy = train_verifier(
        &pairs,
        SampleWeighting::HalfPerClass,
        VerifierFeatureSet::Legacy,
    );
    let shared = train_verifier(
        &pairs,
        SampleWeighting::BalancedByCount,
        VerifierFeatureSet::SharedOnly,
    );

    let (r0_en, mut lats_en) = evaluate_dynamic_choice_with_taxonomy(&rows, &families, "en", None);
    let (r0_pt, mut lats_pt) =
        evaluate_dynamic_choice_with_taxonomy(&rows, &families, "pt-BR", None);
    let (leg_en, _) = evaluate_dynamic_choice_with_taxonomy(&rows, &families, "en", Some(&legacy));
    let (leg_pt, _) =
        evaluate_dynamic_choice_with_taxonomy(&rows, &families, "pt-BR", Some(&legacy));
    let (shr_en, _) = evaluate_dynamic_choice_with_taxonomy(&rows, &families, "en", Some(&shared));
    let (shr_pt, _) =
        evaluate_dynamic_choice_with_taxonomy(&rows, &families, "pt-BR", Some(&shared));

    lats_en.append(&mut lats_pt);
    lats_en.sort_by(|a, b| a.total_cmp(b));

    let teachers = measure_onnx_teachers(&rows, &families);
    let report = json!({
        "schema": 1,
        "generated_at": now_iso8601(),
        "provenance": common::capture(
            "cargo run -p alr-serving --release --features semantic --example v9_0_baseline_audit",
            SUITE_PATH,
            rows.len(),
        ),
        "historical_artifact_verification": check_historical_files(),
        "dynamic_choice_reproduction": {
            "R0_lexical_en": r0_en.to_json(),
            "R0_lexical_pt_br": r0_pt.to_json(),
            "R0_plus_v86_legacy_verifier_en": leg_en.to_json(),
            "R0_plus_v86_legacy_verifier_pt_br": leg_pt.to_json(),
            "R0_plus_v87_shared_only_verifier_en": shr_en.to_json(),
            "R0_plus_v87_shared_only_verifier_pt_br": shr_pt.to_json(),
            "R0_latency_us": {
                "p50": percentile(&lats_en, 50.0),
                "p95": percentile(&lats_en, 95.0),
                "p99": percentile(&lats_en, 99.0),
                "samples": lats_en.len(),
            },
        },
        "verifier_standalone_ranking": {
            "v86_legacy": measure_verifier_ranking(&rows, &families, &legacy),
            "v87_shared_only": measure_verifier_ranking(&rows, &families, &shared),
        },
        "local_onnx_teacher_ceilings": teachers,
    });

    if let Some(parent) = Path::new(OUT_PATH).parent() {
        std::fs::create_dir_all(parent).expect("create audit/v9");
    }
    std::fs::write(
        OUT_PATH,
        serde_json::to_string_pretty(&report).expect("serialize baseline"),
    )
    .expect("write v9.0-baseline.json");

    println!(
        "R0 EN acc={:.2}% (abstain={}/{}) | R0 PT acc={:.2}% (abstain={}/{}) | p50={:.1}us",
        r0_en.covered_correct as f64 / r0_en.covered.max(1) as f64 * 100.0,
        r0_en.covered_abstained,
        r0_en.covered,
        r0_pt.covered_correct as f64 / r0_pt.covered.max(1) as f64 * 100.0,
        r0_pt.covered_abstained,
        r0_pt.covered,
        percentile(&lats_en, 50.0),
    );
    println!("R0 EN taxonomy: {:?}", r0_en.taxonomy);
    println!("R0 PT taxonomy: {:?}", r0_pt.taxonomy);
    println!("SharedOnly+R0 EN taxonomy: {:?}", shr_en.taxonomy);
}
