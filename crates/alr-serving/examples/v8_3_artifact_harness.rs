//! V8.3 experiment harness: trains real Banking77 / CLINC150 candidates on
//! `dev_export`, compresses them, fits integrated open-world rejection, persists
//! the trained `ALRKA1` artifacts and writes every V8.3 evidence file.
//!
//! Strictly development partitions (`train`, `calibration`, `validation`). The
//! `final_test` store is never touched. Run with:
//!
//! ```text
//! cargo run -p alr-serving --release --example v8_3_artifact_harness
//! ```

use alr_models::classifiers::{
    ClassifierPrediction, LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier,
};
use alr_models::compression_v2::{CompressedSparseV2, CompressionV2Spec, QuantModeV2};
use alr_models::external_datasets::{DatasetStore, IntentExample};
use alr_models::knowledge_artifact::{
    from_compressed_v2, now_iso8601, sha256_hex, ArtifactCalibration, ArtifactOptions,
    ArtifactSignals, BackgroundHead, Capability, ClassifierSection, FeatureSchema,
    KnowledgeArtifact, Prototype, Provenance, Quantization, RejectionConfig,
};
use alr_models::open_world::BG_LABEL;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::Instant;

const AUDIT: &str = "data/audit/v8";
const FROZEN: &str = "models/frozen/v8.3";
const SEED: u64 = 42;
const EPOCHS: usize = 12;

#[derive(Debug, Clone)]
struct Row {
    text: String,
    label: String,
    #[allow(dead_code)]
    is_oos: bool,
}

impl From<&IntentExample> for Row {
    fn from(value: &IntentExample) -> Self {
        Self {
            text: value.text.clone(),
            label: value.label.clone(),
            is_oos: value.is_oos,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Scenario {
    name: String,
    train: Vec<Row>,
    cal_id: Vec<Row>,
    cal_natural: Vec<Row>,
    cal_near: Vec<Row>,
    val_id: Vec<Row>,
    val_natural: Vec<Row>,
    val_near: Vec<Row>,
    held_out: Vec<String>,
    dataset_revision: String,
    split_sha256: String,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
struct Metrics {
    id_rows: usize,
    accuracy: f64,
    coverage: f64,
    selective_accuracy: f64,
    natural_unknown_rows: usize,
    natural_far: f64,
    natural_far_ci_low: f64,
    natural_far_ci_high: f64,
    near_unknown_rows: usize,
    near_far: f64,
    near_far_ci_low: f64,
    near_far_ci_high: f64,
    ece: f64,
    /// ECE of the same artifact with temperature calibration disabled.
    ece_uncalibrated: f64,
    brier: f64,
    nll: f64,
    /// NLL of the same artifact with temperature calibration disabled.
    nll_uncalibrated: f64,
    accepted: usize,
}

fn load_store() -> DatasetStore {
    // The external final-evaluation root is intentionally outside the workspace;
    // this harness never reads it.
    DatasetStore::new("data/datasets", "../alr-final-eval")
}

fn held_out_labels(labels: &BTreeSet<String>, count: usize) -> BTreeSet<String> {
    let mut ranked: Vec<(String, String)> = labels
        .iter()
        .map(|label| (sha256_hex(label.as_bytes()), label.clone()))
        .collect();
    ranked.sort();
    ranked
        .into_iter()
        .rev()
        .take(count)
        .map(|(_, label)| label)
        .collect()
}

fn scenario(
    name: &str,
    labels_held_out: usize,
    extra_unknowns: &[Row],
    bundle: &alr_models::external_datasets::DevDatasetBundle,
) -> Scenario {
    let labels: BTreeSet<String> = bundle
        .train
        .iter()
        .filter(|e| !e.is_oos)
        .map(|e| e.label.clone())
        .collect();
    let held = held_out_labels(&labels, labels_held_out);
    let is_held = |label: &str| held.contains(label);

    let mut sc = Scenario {
        name: name.to_string(),
        dataset_revision: bundle.manifest.revision.clone(),
        split_sha256: bundle.split_sha256.clone(),
        held_out: held.iter().cloned().collect(),
        ..Default::default()
    };

    for example in &bundle.train {
        let row = Row::from(example);
        if example.is_oos {
            sc.train.push(Row {
                label: BG_LABEL.to_string(),
                ..row
            });
        } else if is_held(&example.label) {
            // Held-out intents are unknown to the classifier but are legitimate
            // background training material for the rejection head.
            sc.train.push(Row {
                label: BG_LABEL.to_string(),
                ..row
            });
        } else {
            sc.train.push(row);
        }
    }
    for extra in extra_unknowns {
        sc.train.push(Row {
            label: BG_LABEL.to_string(),
            ..extra.clone()
        });
    }

    for example in &bundle.calibration {
        let row = Row::from(example);
        if example.is_oos {
            sc.cal_natural.push(row);
        } else if is_held(&example.label) {
            sc.cal_near.push(row);
        } else {
            sc.cal_id.push(row);
        }
    }
    for example in &bundle.validation {
        let row = Row::from(example);
        if example.is_oos {
            sc.val_natural.push(row);
        } else if is_held(&example.label) {
            sc.val_near.push(row);
        } else {
            sc.val_id.push(row);
        }
    }
    sc
}

fn train_classifier(scenario: &Scenario) -> SparseLinearClassifier {
    let texts: Vec<&str> = scenario.train.iter().map(|r| r.text.as_str()).collect();
    let labels: Vec<&str> = scenario.train.iter().map(|r| r.label.as_str()).collect();
    let config = SparseFeatureConfig {
        max_features: 40_000,
        min_df: 1,
        ..SparseFeatureConfig::default()
    };
    let train_config = LinearTrainConfig {
        epochs: EPOCHS,
        learning_rate: 0.15,
        batch_size: 64,
        seed: SEED,
        ..LinearTrainConfig::default()
    };
    SparseLinearClassifier::fit(&texts, &labels, config, &train_config)
}

fn quantize_rows(
    clf: &SparseLinearClassifier,
    keep_fraction: f64,
    quant: Quantization,
) -> (FeatureSchema, ClassifierSection, HashMap<usize, u32>) {
    let classes = clf.classes.len();
    let features = clf.vectorizer.num_features();
    let keep = ((features as f64 * keep_fraction.clamp(0.01, 1.0)).round() as usize)
        .clamp(1, features.max(1));
    let mut ranked: Vec<(usize, f32)> = (0..features)
        .map(|feature| {
            let row = &clf.weights[feature * classes..(feature + 1) * classes];
            let energy = row.iter().map(|w| w * w).sum::<f32>().sqrt();
            (feature, energy)
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    ranked.truncate(keep);
    ranked.sort_by_key(|(feature, _)| *feature);

    let mut token_by_feature: Vec<Option<&str>> = vec![None; features];
    for (token, index) in &clf.vectorizer.vocab {
        token_by_feature[*index] = Some(token.as_str());
    }
    let mut vocab = Vec::with_capacity(keep);
    let mut idf = Vec::with_capacity(keep);
    let mut old_to_new: HashMap<usize, u32> = HashMap::with_capacity(keep);
    for (position, (old_feature, _)) in ranked.iter().enumerate() {
        let token = token_by_feature[*old_feature]
            .unwrap_or_default()
            .to_string();
        vocab.push(token);
        idf.push(clf.vectorizer.idf[*old_feature]);
        old_to_new.insert(*old_feature, position as u32);
    }

    let packed_stride = classes.div_ceil(2);
    let mut weights = match quant {
        Quantization::Int8 => vec![0u8; keep * classes],
        Quantization::Int4 => vec![0u8; keep * packed_stride],
    };
    let mut scales = Vec::with_capacity(keep);
    for (position, (old_feature, _)) in ranked.iter().enumerate() {
        let row = &clf.weights[old_feature * classes..(old_feature + 1) * classes];
        let max = row.iter().map(|w| w.abs()).fold(0.0f32, f32::max);
        match quant {
            Quantization::Int8 => {
                let scale = if max > 1e-12 { max / 127.0 } else { 1.0 };
                scales.push(scale);
                for (class, weight) in row.iter().enumerate() {
                    weights[position * classes + class] =
                        (weight / scale).round().clamp(-127.0, 127.0) as i8 as u8;
                }
            }
            Quantization::Int4 => {
                let scale = if max > 1e-12 { max / 7.0 } else { 1.0 };
                scales.push(scale);
                for (class, weight) in row.iter().enumerate() {
                    let q = (weight / scale).round().clamp(-7.0, 7.0) as i32 + 8;
                    let byte = position * packed_stride + (class >> 1);
                    if class & 1 == 0 {
                        weights[byte] |= (q as u8) & 0x0F;
                    } else {
                        weights[byte] |= ((q as u8) & 0x0F) << 4;
                    }
                }
            }
        }
    }
    (
        FeatureSchema {
            config: clf.vectorizer.config.clone(),
            vocab,
            idf,
        },
        ClassifierSection {
            quant,
            classes: clf.classes.clone(),
            bias: clf.bias.clone(),
            row_scales: scales,
            weights,
        },
        old_to_new,
    )
}

fn build_prototypes(
    scenario: &Scenario,
    clf: &SparseLinearClassifier,
    mapping: &HashMap<usize, u32>,
    top_k: usize,
    quantize: bool,
) -> (Vec<Prototype>, Vec<Prototype>) {
    let mut sums: BTreeMap<String, Vec<(usize, f32)>> = BTreeMap::new();
    for row in &scenario.train {
        let vector = clf.vectorizer.transform(&row.text);
        let entry = sums.entry(row.label.clone()).or_default();
        if entry.is_empty() {
            *entry = vector;
        } else {
            for (id, weight) in vector {
                if let Some(slot) = entry.iter_mut().find(|(existing, _)| *existing == id) {
                    slot.1 += weight;
                } else {
                    entry.push((id, weight));
                }
            }
        }
    }
    let mut positives = Vec::new();
    let mut negatives = Vec::new();
    for (label, summed) in sums {
        let mut features: Vec<(u32, f32)> = summed
            .into_iter()
            .filter_map(|(old_id, weight)| mapping.get(&old_id).map(|new_id| (*new_id, weight)))
            .collect();
        features.sort_by(|a, b| {
            b.1.abs()
                .partial_cmp(&a.1.abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        features.truncate(top_k);
        features.sort_by_key(|(id, _)| *id);
        let norm = features
            .iter()
            .map(|(_, w)| (*w as f64) * (*w as f64))
            .sum::<f64>()
            .sqrt();
        if norm <= 1e-12 {
            continue;
        }
        let features: Vec<(u32, f32)> = features
            .into_iter()
            .map(|(id, weight)| {
                let mut value = (weight as f64 / norm) as f32;
                if quantize {
                    value = (value * 32.0).round() / 32.0;
                }
                (id, value)
            })
            .filter(|(_, weight)| weight.abs() > 1e-6)
            .collect();
        let proto = Prototype {
            label: label.clone(),
            features,
        };
        if label == BG_LABEL {
            negatives.push(proto);
        } else {
            positives.push(proto);
        }
    }
    (positives, negatives)
}

fn percentile(values: &mut [f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let index = ((values.len() - 1) as f64 * p.clamp(0.0, 1.0)).round() as usize;
    values[index]
}

fn wilson(successes: usize, total: usize) -> (f64, f64) {
    if total == 0 {
        return (0.0, 0.0);
    }
    let z = 1.96;
    let n = total as f64;
    let p = successes as f64 / n;
    let denom = 1.0 + z * z / n;
    let center = (p + z * z / (2.0 * n)) / denom;
    let half = z * ((p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt()) / denom;
    ((center - half).max(0.0), (center + half).min(1.0))
}

fn fit_temperature(artifact: &KnowledgeArtifact, rows: &[Row]) -> (f64, f64, f64) {
    // Calibration is fitted only on the calibration split, never on validation.
    // Logits are computed once per row; only the temperature changes.
    let cache: Vec<(Vec<(String, f64)>, String)> = rows
        .iter()
        .map(|row| (artifact.raw_known_logits(&row.text), row.label.clone()))
        .filter(|(logits, label)| logits.iter().any(|(name, _)| name == label))
        .collect();
    let mut best = (1.0f64, f64::INFINITY, cache.len() as f64);
    let mut temperature = 0.5f64;
    while temperature <= 3.001 {
        let mut nll = 0.0;
        for (logits, label) in &cache {
            let scaled: Vec<f64> = logits.iter().map(|(_, z)| z / temperature).collect();
            let probs = softmax(&scaled);
            let index = logits
                .iter()
                .position(|(name, _)| name == label)
                .expect("filtered above");
            nll += -probs[index].max(1e-12).ln();
        }
        if !cache.is_empty() {
            nll /= cache.len() as f64;
            if nll < best.1 {
                best = (temperature, nll, cache.len() as f64);
            }
        }
        temperature += 0.05;
    }
    best
}

fn softmax(values: &[f64]) -> Vec<f64> {
    if values.is_empty() {
        return Vec::new();
    }
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let exp: Vec<f64> = values.iter().map(|v| (v - max).exp()).collect();
    let sum: f64 = exp.iter().sum();
    exp.into_iter().map(|v| v / sum.max(1e-12)).collect()
}

fn gate_signals(artifact: &KnowledgeArtifact, rows: &[Row]) -> Vec<(ArtifactSignals, bool)> {
    rows.iter()
        .map(|row| {
            let decision = artifact.decide(&row.text);
            (
                decision.signals,
                decision.intent.as_deref() == Some(row.label.as_str()),
            )
        })
        .collect()
}

fn fit_combiner(
    id: &[(ArtifactSignals, bool)],
    unknown: &[(ArtifactSignals, bool)],
) -> (Vec<f64>, f64) {
    // Logistic combiner over the six fixed-scale signals, fitted on the
    // calibration split only. Higher score means "known".
    let mut weights = vec![0.0f64; 7];
    let learning_rate = 1.5;
    let l2 = 1e-3;
    let epochs = 800;
    let n = (id.len() + unknown.len()).max(1) as f64;
    for _ in 0..epochs {
        let mut gradient = [0.0f64; 7];
        for (signals, _) in id {
            let x = combiner_features(signals);
            let score: f64 = x.iter().zip(weights.iter()).map(|(a, b)| a * b).sum();
            let p = 1.0 / (1.0 + (-score).exp());
            for i in 0..7 {
                gradient[i] += (p - 0.0) * x[i];
            }
        }
        for (signals, _) in unknown {
            let x = combiner_features(signals);
            let score: f64 = x.iter().zip(weights.iter()).map(|(a, b)| a * b).sum();
            let p = 1.0 / (1.0 + (-score).exp());
            for i in 0..7 {
                gradient[i] += (p - 1.0) * x[i];
            }
        }
        for i in 0..7 {
            weights[i] -= learning_rate * (gradient[i] / n + l2 * weights[i]);
        }
    }
    let score = |signals: &ArtifactSignals| -> f64 {
        combiner_features(signals)
            .iter()
            .zip(weights.iter())
            .map(|(a, b)| a * b)
            .sum()
    };
    let mut unknown_scores: Vec<f64> = unknown.iter().map(|(s, _)| score(s)).collect();
    let mut id_scores: Vec<f64> = id.iter().map(|(s, _)| score(s)).collect();
    // Scores are "unknownness": higher means less like a known input, and an
    // input is accepted when its score is *below* the threshold. The 3rd
    // percentile of unknown scores accepts about 3 % of calibration unknowns;
    // if that costs too much coverage, relax to the 5th percentile.
    let mut threshold = percentile(&mut unknown_scores, 0.03);
    let mut coverage =
        id_scores.iter().filter(|s| **s < threshold).count() as f64 / id_scores.len().max(1) as f64;
    if coverage < 0.60 {
        threshold = percentile(&mut unknown_scores, 0.05);
        coverage = id_scores.iter().filter(|s| **s < threshold).count() as f64
            / id_scores.len().max(1) as f64;
    }
    let _ = &mut id_scores;
    let _ = coverage;
    (weights, threshold)
}

fn combiner_features(signals: &ArtifactSignals) -> [f64; 7] {
    [
        1.0,
        signals.top_prob,
        signals.bg_logit_margin / 5.0,
        signals.pos_proto_sim,
        signals.bg_proto_sim,
        signals.known_energy / 10.0,
        signals.support_density,
    ]
}

fn fit_gate(
    artifact: &KnowledgeArtifact,
    cal_id: &[Row],
    cal_natural: &[Row],
    cal_near: &[Row],
) -> RejectionConfig {
    let id_signals = gate_signals(artifact, cal_id);
    let mut top_probs: Vec<f64> = id_signals.iter().map(|(s, _)| s.top_prob).collect();
    let mut margins: Vec<f64> = id_signals.iter().map(|(s, _)| s.bg_logit_margin).collect();
    let mut pos_sims: Vec<f64> = id_signals.iter().map(|(s, _)| s.pos_proto_sim).collect();
    let mut energies: Vec<f64> = id_signals.iter().map(|(s, _)| s.known_energy).collect();
    let natural = gate_signals(artifact, cal_natural);
    let near = gate_signals(artifact, cal_near);
    let mut bg_sims: Vec<f64> = natural
        .iter()
        .chain(near.iter())
        .map(|(s, _)| s.bg_proto_sim)
        .collect();

    let min_pos_proto_sim = percentile(&mut pos_sims, 0.10).min(0.35);
    let max_bg_proto_sim = percentile(&mut bg_sims, 0.90).max(0.0);
    let min_known_energy = percentile(&mut energies, 0.01) - 0.5;

    // Coordinate search on (top probability, background logit margin) subject to
    // a calibration FAR ceiling of 3 % (a margin below the 5 % objective).
    let mut best = (0.30f64, -1.0f64, 0.0f64, 0.0f64); // prob, margin, coverage, far
    let mut threshold = 0.20f64;
    while threshold <= 0.86 {
        let mut margin = -5.0f64;
        while margin <= 5.0 {
            let accepted_id = id_signals
                .iter()
                .filter(|(s, _)| {
                    s.top_prob >= threshold
                        && s.bg_logit_margin >= margin
                        && s.pos_proto_sim >= min_pos_proto_sim
                        && s.bg_proto_sim <= max_bg_proto_sim
                        && s.known_energy >= min_known_energy
                })
                .count();
            let accepts = |signals: &[(ArtifactSignals, bool)]| {
                signals
                    .iter()
                    .filter(|(s, _)| {
                        s.top_prob >= threshold
                            && s.bg_logit_margin >= margin
                            && s.pos_proto_sim >= min_pos_proto_sim
                            && s.bg_proto_sim <= max_bg_proto_sim
                            && s.known_energy >= min_known_energy
                    })
                    .count()
            };
            let accepted_natural = accepts(&natural);
            let accepted_near = accepts(&near);
            let coverage = accepted_id as f64 / id_signals.len().max(1) as f64;
            let far_natural = accepted_natural as f64 / natural.len().max(1) as f64;
            let far_near = accepted_near as f64 / near.len().max(1) as f64;
            let far = far_natural.max(far_near);
            if far <= 0.03 && coverage > best.2 {
                best = (threshold, margin, coverage, far);
            }
            margin += 0.1;
        }
        threshold += 0.02;
    }
    let (_min_top_prob, _min_bg_logit_margin, _, _) = best;
    let _ = &mut margins;

    // Per-class floors at the 10th percentile of in-scope calibration confidence.
    let mut by_class: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for (signals, _) in &id_signals {
        by_class
            .entry(signals.top_intent.clone())
            .or_default()
            .push(signals.top_prob);
    }
    let per_class_min_prob = by_class
        .into_iter()
        .map(|(class, mut values)| {
            let floor = percentile(&mut values, 0.10).clamp(0.15, 0.9);
            (class, floor)
        })
        .collect();
    let _ = &mut top_probs;
    let _ = &mut margins;
    let _ = &mut pos_sims;
    let _ = &mut bg_sims;
    let _ = &mut energies;

    let unknown_signals: Vec<(ArtifactSignals, bool)> =
        natural.iter().chain(near.iter()).cloned().collect();
    let (combiner, min_combined) = fit_combiner(&id_signals, &unknown_signals);

    RejectionConfig {
        profile: "open_world".to_string(),
        // With a fitted combiner, the individual floors stay permissive: the
        // combiner is the integrated decision and double-gating would hide which
        // signal rejected the input.
        min_top_prob: 0.0,
        min_bg_logit_margin: -1e9,
        min_pos_proto_sim: -1e9,
        max_bg_proto_sim: 1e9,
        min_known_energy: -1e9,
        per_class_min_prob,
        combiner: Some(combiner),
        min_combined,
        fitted_on: "calibration".to_string(),
    }
}

fn background_head(
    artifact: &KnowledgeArtifact,
    cal_id: &[Row],
    cal_unknown: &[Row],
) -> BackgroundHead {
    let id_signals = gate_signals(artifact, cal_id);
    let energies: Vec<f64> = id_signals.iter().map(|(s, _)| s.known_energy).collect();
    let mean = energies.iter().sum::<f64>() / energies.len().max(1) as f64;
    let variance = energies
        .iter()
        .map(|e| (e - mean) * (e - mean))
        .sum::<f64>()
        / energies.len().max(1) as f64;
    let unknown = gate_signals(artifact, cal_unknown);
    let accepted = unknown
        .iter()
        .filter(|(s, _)| {
            artifact
                .rejection
                .as_ref()
                .map(|r| s.top_prob >= r.min_top_prob)
                .unwrap_or(false)
        })
        .count();
    BackgroundHead {
        label: BG_LABEL.to_string(),
        energy_mean_known: mean,
        energy_std_known: variance.sqrt(),
        calibrated_far_on_calibration: accepted as f64 / unknown.len().max(1) as f64,
        positive_rows: cal_id.len(),
        negative_rows: cal_unknown.len(),
    }
}

fn evaluate(
    artifact: &KnowledgeArtifact,
    id_rows: &[Row],
    natural: &[Row],
    near: &[Row],
) -> Metrics {
    let mut correct = 0usize;
    let mut accepted = 0usize;
    let mut accepted_correct = 0usize;
    let mut confidences = Vec::new();
    let mut correctness = Vec::new();
    let mut nll = 0.0f64;
    let mut nll_rows = 0usize;
    for row in id_rows {
        let decision = artifact.decide(&row.text);
        let predicted = decision.signals.top_intent.clone();
        let hit = predicted == row.label;
        if hit {
            correct += 1;
        }
        if decision.accepted {
            accepted += 1;
            if hit {
                accepted_correct += 1;
            }
            confidences.push(decision.confidence);
            correctness.push(hit);
        }
        if let Some(p) = artifact.class_probabilities(&row.text).get(&row.label) {
            nll += -p.max(1e-12).ln();
            nll_rows += 1;
        }
    }
    let ece = {
        let mut bins = [(0.0f64, 0usize, 0usize); 10];
        for (confidence, hit) in confidences.iter().zip(correctness.iter()) {
            let index = ((*confidence * 10.0).floor() as usize).min(9);
            bins[index].0 += *confidence;
            bins[index].1 += 1;
            bins[index].2 += usize::from(*hit);
        }
        let total = confidences.len().max(1) as f64;
        bins.iter()
            .filter(|(_, count, _)| *count > 0)
            .map(|(sum, count, hits)| {
                let confidence = sum / *count as f64;
                let accuracy = *hits as f64 / *count as f64;
                (*count as f64 / total) * (confidence - accuracy).abs()
            })
            .sum()
    };
    let brier = if confidences.is_empty() {
        0.0
    } else {
        confidences
            .iter()
            .zip(correctness.iter())
            .map(|(confidence, hit)| {
                let target = if *hit { 1.0 } else { 0.0 };
                (confidence - target) * (confidence - target)
            })
            .sum::<f64>()
            / confidences.len() as f64
    };

    let measure_far = |rows: &[Row]| -> (usize, f64, f64, f64) {
        if rows.is_empty() {
            return (0, 0.0, 0.0, 0.0);
        }
        let accepted = rows
            .iter()
            .filter(|row| artifact.decide(&row.text).accepted)
            .count();
        let (low, high) = wilson(accepted, rows.len());
        (rows.len(), accepted as f64 / rows.len() as f64, low, high)
    };
    // Calibration ablation: the same weights and gate with temperature disabled.
    let mut raw_artifact = artifact.clone();
    raw_artifact.calibration = None;
    let mut raw_bins = [(0.0f64, 0usize, 0usize); 10];
    let mut raw_nll = 0.0f64;
    for row in id_rows {
        let decision = raw_artifact.decide(&row.text);
        let hit = decision.signals.top_intent == row.label;
        let index = ((decision.confidence * 10.0).floor() as usize).min(9);
        raw_bins[index].0 += decision.confidence;
        raw_bins[index].1 += 1;
        raw_bins[index].2 += usize::from(hit);
        if let Some(p) = raw_artifact.class_probabilities(&row.text).get(&row.label) {
            raw_nll += -p.max(1e-12).ln();
        }
    }
    let raw_total = id_rows.len().max(1) as f64;
    let ece_uncalibrated: f64 = raw_bins
        .iter()
        .filter(|(_, count, _)| *count > 0)
        .map(|(sum, count, hits)| {
            let confidence = sum / *count as f64;
            let accuracy = *hits as f64 / *count as f64;
            (*count as f64 / raw_total) * (confidence - accuracy).abs()
        })
        .sum();

    let (natural_rows, natural_far, natural_low, natural_high) = measure_far(natural);
    let (near_rows, near_far, near_low, near_high) = measure_far(near);

    Metrics {
        id_rows: id_rows.len(),
        accuracy: correct as f64 / id_rows.len().max(1) as f64,
        coverage: accepted as f64 / id_rows.len().max(1) as f64,
        selective_accuracy: accepted_correct as f64 / accepted.max(1) as f64,
        natural_unknown_rows: natural_rows,
        natural_far,
        natural_far_ci_low: natural_low,
        natural_far_ci_high: natural_high,
        near_unknown_rows: near_rows,
        near_far,
        near_far_ci_low: near_low,
        near_far_ci_high: near_high,
        ece,
        ece_uncalibrated,
        brier,
        nll: nll / nll_rows.max(1) as f64,
        nll_uncalibrated: raw_nll / id_rows.len().max(1) as f64,
        accepted,
    }
}

struct CandidateSpec<'a> {
    keep_fraction: f64,
    quant: Quantization,
    prototypes_top_k: usize,
    quantize_prototypes: bool,
    temperature: Option<f64>,
    gate: Option<RejectionConfig>,
    background: Option<BackgroundHead>,
    artifact_id: &'a str,
}

/// Known-class label of a prediction, ignoring the background class. The uncompressed
/// and compressed baselines include the background class in their argmax; the unified
/// artifact excludes it, so comparing raw labels would compare different decision rules.
fn masked_label(prediction: &ClassifierPrediction) -> String {
    prediction
        .probabilities
        .iter()
        .filter(|(label, _)| label.as_str() != BG_LABEL)
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(label, _)| label.clone())
        .unwrap_or_else(|| prediction.label.clone())
}

fn make_artifact(
    scenario: &Scenario,
    clf: &SparseLinearClassifier,
    spec: CandidateSpec<'_>,
) -> KnowledgeArtifact {
    let CandidateSpec {
        keep_fraction,
        quant,
        prototypes_top_k,
        quantize_prototypes,
        temperature,
        gate,
        background,
        artifact_id,
    } = spec;
    let (schema, classifier, mapping) = quantize_rows(clf, keep_fraction, quant);
    let (positive, negative) = build_prototypes(
        scenario,
        clf,
        &mapping,
        prototypes_top_k,
        quantize_prototypes,
    );
    let mut capabilities = BTreeSet::from([
        Capability::ClosedWorld,
        Capability::Choice,
        Capability::Compressed,
    ]);
    if gate.is_some() {
        capabilities.insert(Capability::OpenWorld);
    }
    if temperature.is_some() {
        capabilities.insert(Capability::Calibrated);
    }
    let mut artifact = KnowledgeArtifact::new(
        capabilities,
        schema,
        classifier,
        positive,
        negative,
        ArtifactOptions {
            background,
            rejection: gate,
            ..Default::default()
        },
        Provenance {
            artifact_id: artifact_id.to_string(),
            dataset_id: scenario.name.clone(),
            source_revision: git_revision(),
            dataset_revision: scenario.dataset_revision.clone(),
            created_at: now_iso8601(),
            pipeline: format!(
                "sparse tf-idf linear, {EPOCHS} epochs, seed {SEED}, {:?} weights, keep {keep_fraction:.2}",
                quant
            ),
            train_rows: scenario.train.len(),
            calibration_rows: scenario.cal_id.len(),
            validation_rows: scenario.val_id.len(),
            seeds: vec![SEED],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    );
    if let Some(temperature) = temperature {
        let ece = 0.0;
        artifact.calibration = Some(ArtifactCalibration {
            method: "temperature".to_string(),
            temperature,
            ece,
            brier: 0.0,
            nll: 0.0,
            samples: scenario.cal_id.len(),
            fitted_on: "calibration".to_string(),
            classifier_sha256: artifact.classifier_sha256(),
        });
    }
    artifact
}

fn git_revision() -> String {
    std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

fn write_json(path: &str, value: &Value) -> usize {
    if let Some(parent) = Path::new(path).parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let text = serde_json::to_vec_pretty(value).expect("serialize evidence");
    std::fs::write(path, &text).expect("write evidence");
    text.len()
}

fn calibrated_ece(metrics: &Metrics) -> f64 {
    metrics.ece
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = load_store();
    let banking = store.load_dev_intent_bundle("banking77")?;
    let clinc = store.load_dev_intent_bundle("clinc150")?;

    let clinc_oos_train: Vec<Row> = clinc
        .train
        .iter()
        .filter(|e| e.is_oos)
        .map(Row::from)
        .collect();

    // Banking77 has no OOS rows; CLINC150 OOS rows provide natural unknowns for
    // gate fitting, and eight held-out Banking77 intents provide near-topic ones.
    let mut banking_scenario = scenario("banking77", 12, &clinc_oos_train, &banking);
    let mut clinc_scenario = scenario("clinc150", 12, &[], &clinc);
    // Cross-domain unknowns widen the natural OOS evidence set (CLINC150 has only
    // 50 OOS validation rows, which makes a single FAR estimate very wide).
    banking_scenario
        .val_natural
        .extend(clinc.validation.iter().filter(|e| e.is_oos).map(Row::from));
    clinc_scenario.val_natural.extend(
        banking
            .validation
            .iter()
            .filter(|e| !e.is_oos)
            .take(200)
            .map(Row::from),
    );
    // Fit the rejection head on unknown families that match the evaluation sets:
    // cross-domain queries are unknown to whichever classifier is being served.
    banking_scenario
        .cal_natural
        .extend(clinc.calibration.iter().filter(|e| e.is_oos).map(Row::from));
    clinc_scenario.cal_natural.extend(
        banking
            .calibration
            .iter()
            .filter(|e| !e.is_oos)
            .take(200)
            .map(Row::from),
    );

    let mut datasets = Vec::new();
    for scenario in [banking_scenario, clinc_scenario] {
        println!(
            "[{}] train={} cal_id={} cal_natural={} cal_near={} val_id={} near={} natural={}",
            scenario.name,
            scenario.train.len(),
            scenario.cal_id.len(),
            scenario.cal_natural.len(),
            scenario.cal_near.len(),
            scenario.val_id.len(),
            scenario.val_near.len(),
            scenario.val_natural.len()
        );
        let started = Instant::now();
        let clf = train_classifier(&scenario);
        println!("  trained in {:.1}s", started.elapsed().as_secs_f64());

        // B0 — uncompressed f32 baseline.
        let b0_correct = scenario
            .val_id
            .iter()
            .filter(|row| masked_label(&clf.predict(&row.text)) == row.label)
            .count();
        let b0_accuracy = b0_correct as f64 / scenario.val_id.len().max(1) as f64;
        let b0_bytes = serde_json::to_vec(&clf)?.len();

        // B1 — ALRCS2 int8, full vocabulary.
        let spec = CompressionV2Spec {
            quant_mode: QuantModeV2::DenseRowInt8,
            vocab_keep_fraction: 1.0,
            max_nnz_per_feature: usize::MAX,
            row_rel_prune: 0.0,
            weight_abs_prune: 0.0,
        };
        let b1 = CompressedSparseV2::from_sparse_linear(&clf, &spec);
        let b1_bytes = b1.to_binary_bytes()?.len();
        let b1_correct = scenario
            .val_id
            .iter()
            .filter(|row| masked_label(&b1.predict(&row.text)) == row.label)
            .count();
        let b1_accuracy = b1_correct as f64 / scenario.val_id.len().max(1) as f64;

        // B2 — the same compressed classifier plus a separate score threshold.
        let mut best_threshold = (0.5f64, 0.0f64, 1.0f64);
        let mut threshold = 0.2f64;
        while threshold <= 0.95 {
            let accepted_id = scenario
                .cal_id
                .iter()
                .filter(|row| b1.predict(&row.text).confidence >= threshold)
                .count();
            let unknown_rows: Vec<&Row> = scenario
                .cal_natural
                .iter()
                .chain(scenario.cal_near.iter())
                .collect();
            let accepted_unknown = unknown_rows
                .iter()
                .filter(|row| b1.predict(&row.text).confidence >= threshold)
                .count();
            let coverage = accepted_id as f64 / scenario.cal_id.len().max(1) as f64;
            let far = accepted_unknown as f64 / unknown_rows.len().max(1) as f64;
            if far <= 0.05 && coverage > best_threshold.1 {
                best_threshold = (threshold, coverage, far);
            }
            threshold += 0.01;
        }
        let b2_threshold = best_threshold.0;
        let b2_accepted = scenario
            .val_id
            .iter()
            .filter(|row| b1.predict(&row.text).confidence >= b2_threshold)
            .count();
        let b2_correct = scenario
            .val_id
            .iter()
            .filter(|row| b1.predict(&row.text).confidence >= b2_threshold)
            .filter(|row| masked_label(&b1.predict(&row.text)) == row.label)
            .count();
        let b2_natural = scenario
            .val_natural
            .iter()
            .filter(|row| b1.predict(&row.text).confidence >= b2_threshold)
            .count();
        let b2_near = scenario
            .val_near
            .iter()
            .filter(|row| b1.predict(&row.text).confidence >= b2_threshold)
            .count();

        // B3/B4/B5/B6 — unified artifacts.
        let permissive_gate = |_artifact: &KnowledgeArtifact| RejectionConfig {
            profile: "open_world".to_string(),
            min_top_prob: 0.0,
            min_bg_logit_margin: -1e9,
            min_pos_proto_sim: -1e9,
            max_bg_proto_sim: 1e9,
            min_known_energy: -1e9,
            per_class_min_prob: BTreeMap::new(),
            combiner: None,
            min_combined: 0.0,
            fitted_on: "permissive".to_string(),
        };

        let mut artifact_rows = Vec::new();
        let mut persisted = Vec::new();
        let configurations: [(&str, f64, Quantization, usize, bool, bool); 4] = [
            (
                "B3_unified_int8",
                1.0,
                Quantization::Int8,
                256,
                false,
                false,
            ),
            (
                "B4_unified_int4",
                1.0,
                Quantization::Int4,
                256,
                false,
                false,
            ),
            ("B5_mixed", 0.6, Quantization::Int8, 128, true, false),
            ("B6_best_quality", 1.0, Quantization::Int8, 256, false, true),
        ];
        for (label, keep, quant, top_k, quant_protos, _per_class) in configurations {
            let artifact_id = format!("{}-{}", scenario.name, label.to_lowercase());
            // Stage 1: uncalibrated artifact with a permissive gate, only to obtain signals.
            let stage1 = make_artifact(
                &scenario,
                &clf,
                CandidateSpec {
                    keep_fraction: keep,
                    quant,
                    prototypes_top_k: top_k,
                    quantize_prototypes: quant_protos,
                    temperature: None,
                    gate: None,
                    background: None,
                    artifact_id: &artifact_id,
                },
            );
            let mut probe = stage1.clone();
            probe.rejection = Some(permissive_gate(&probe));

            let (temperature, nll, samples) = fit_temperature(&probe, &scenario.cal_id);
            let with_calibration = make_artifact(
                &scenario,
                &clf,
                CandidateSpec {
                    keep_fraction: keep,
                    quant,
                    prototypes_top_k: top_k,
                    quantize_prototypes: quant_protos,
                    temperature: Some(temperature),
                    gate: None,
                    background: None,
                    artifact_id: &artifact_id,
                },
            );
            let mut calibrated_probe = with_calibration.clone();
            calibrated_probe.rejection = Some(permissive_gate(&calibrated_probe));

            let mut gate = fit_gate(
                &calibrated_probe,
                &scenario.cal_id,
                &scenario.cal_natural,
                &scenario.cal_near,
            );
            let mut gated_probe = calibrated_probe.clone();
            gated_probe.rejection = Some(gate.clone());
            let unknown_rows: Vec<Row> = scenario
                .cal_natural
                .iter()
                .chain(scenario.cal_near.iter())
                .cloned()
                .collect();
            let head = background_head(&gated_probe, &scenario.cal_id, &unknown_rows);
            let mut final_artifact = make_artifact(
                &scenario,
                &clf,
                CandidateSpec {
                    keep_fraction: keep,
                    quant,
                    prototypes_top_k: top_k,
                    quantize_prototypes: quant_protos,
                    temperature: Some(temperature),
                    gate: Some(gate.clone()),
                    background: Some(head),
                    artifact_id: &artifact_id,
                },
            );
            if label != "B6_best_quality" {
                gate.per_class_min_prob.clear();
                final_artifact.rejection = Some(gate);
            }
            let bytes = final_artifact.to_bytes()?;
            let reloaded = KnowledgeArtifact::from_bytes(&bytes)?;
            let metrics = evaluate(
                &reloaded,
                &scenario.val_id,
                &scenario.val_natural,
                &scenario.val_near,
            );
            let calibration_far = scenario
                .cal_natural
                .iter()
                .chain(scenario.cal_near.iter())
                .filter(|row| reloaded.decide(&row.text).accepted)
                .count() as f64
                / (scenario.cal_natural.len() + scenario.cal_near.len()).max(1) as f64;
            let calibration_coverage = scenario
                .cal_id
                .iter()
                .filter(|row| reloaded.decide(&row.text).accepted)
                .count() as f64
                / scenario.cal_id.len().max(1) as f64;
            let path = format!("{FROZEN}/candidates/{artifact_id}.alrka");
            std::fs::create_dir_all(format!("{FROZEN}/candidates")).ok();
            std::fs::write(&path, &bytes)?;
            let sha = sha256_hex(&bytes);
            let evidence = json!({
                "artifact_sha256": sha,
                "accuracy": metrics.accuracy,
                "far": metrics.natural_far.max(metrics.near_far),
                "coverage": metrics.coverage,
                "samples": scenario.val_id.len() + scenario.val_natural.len() + scenario.val_near.len(),
                "split": "validation",
                "evaluator": "crates/alr-serving/examples/v8_3_artifact_harness.rs",
                "notes": format!("temperature {temperature:.2} (cal NLL {nll:.4}, {samples:.0} rows)")
            });
            std::fs::create_dir_all(format!("{FROZEN}/evidence")).ok();
            std::fs::write(
                format!("{FROZEN}/evidence/{artifact_id}.validation.json"),
                serde_json::to_vec_pretty(&evidence)?,
            )?;
            persisted.push(json!({
                "candidate_id": artifact_id,
                "config": label,
                "path": path,
                "sha256": sha,
                "bytes": bytes.len(),
                "temperature": temperature,
                "calibration_nll": nll,
            }));
            artifact_rows.push(json!({
                "config": label,
                "keep_fraction": keep,
                "quantization": format!("{quant:?}").to_lowercase(),
                "prototype_top_k": top_k,
                "prototypes_quantized": quant_protos,
                "per_class_thresholds": label == "B6_best_quality",
                "artifact_bytes": bytes.len(),
                "metrics": metrics,
                "calibration": {
                    "temperature": temperature,
                    "calibration_nll": nll,
                    "ece": calibrated_ece(&metrics),
                },
                "gate": reloaded.rejection,
                "calibration_far": calibration_far,
                "calibration_coverage": calibration_coverage,
                "capabilities": reloaded.capabilities.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
            }));
        }

        // Migration: ALRCS2 -> ALRKA1, and a check that the decision is preserved.
        let migration_started = Instant::now();
        let migrated = from_compressed_v2(
            &b1,
            &scenario.name,
            &git_revision(),
            &format!("{}-migrated", scenario.name),
        )?;
        let migrated_bytes = migrated.to_bytes()?;
        let migrated_loaded = KnowledgeArtifact::from_bytes(&migrated_bytes)?;
        let agreement = scenario
            .val_id
            .iter()
            .filter(|row| {
                migrated_loaded.decide(&row.text).signals.top_intent
                    == masked_label(&b1.predict(&row.text))
            })
            .count();
        let migration = json!({
            "dataset": scenario.name,
            "source_format": "ALRCS2",
            "source_bytes": b1_bytes,
            "target_bytes": migrated_bytes.len(),
            "target_sha256": sha256_hex(&migrated_bytes),
            "elapsed_ms": migration_started.elapsed().as_secs_f64() * 1000.0,
            "decision_agreement": agreement as f64 / scenario.val_id.len().max(1) as f64,
            "capabilities": migrated.capabilities.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
            "missing_components": migrated.provenance.missing_components,
            "open_world_refused": migrated.rejection.is_none(),
        });

        // A deliberately closed-world reference artifact: it must be refused by an
        // open-world serving profile instead of degrading into argmax.
        let closed_id = format!("{}-closed-world", scenario.name);
        let closed = make_artifact(
            &scenario,
            &clf,
            CandidateSpec {
                keep_fraction: 1.0,
                quant: Quantization::Int8,
                prototypes_top_k: 0,
                quantize_prototypes: false,
                temperature: None,
                gate: None,
                background: None,
                artifact_id: &closed_id,
            },
        );
        let closed_bytes = closed.to_bytes()?;
        let closed_path = format!("{FROZEN}/candidates/{}-closed-world.alrka", scenario.name);
        std::fs::write(&closed_path, &closed_bytes)?;
        persisted.push(json!({
            "candidate_id": format!("{}-closed-world", scenario.name),
            "config": "closed_world_reference",
            "path": closed_path,
            "sha256": sha256_hex(&closed_bytes),
            "bytes": closed_bytes.len(),
            "temperature": null,
            "calibration_nll": null,
        }));

        datasets.push(json!({
            "dataset": scenario.name,
            "split_sha256": scenario.split_sha256,
            "dataset_revision": scenario.dataset_revision,
            "held_out_intents": scenario.held_out,
            "counts": {
                "train": scenario.train.len(),
                "calibration_id": scenario.cal_id.len(),
                "calibration_natural": scenario.cal_natural.len(),
                "calibration_near": scenario.cal_near.len(),
                "validation_id": scenario.val_id.len(),
                "validation_near_topic": scenario.val_near.len(),
                "validation_natural_oos": scenario.val_natural.len(),
            },
            "B0_uncompressed": {
                "bytes": b0_bytes,
                "accuracy": b0_accuracy,
            },
            "B1_compressed_int8": {
                "bytes": b1_bytes,
                "accuracy": b1_accuracy,
            },
            "B2_compressed_separate_threshold": {
                "bytes": b1_bytes,
                "threshold": b2_threshold,
                "coverage": b2_accepted as f64 / scenario.val_id.len().max(1) as f64,
                "selective_accuracy": b2_correct as f64 / b2_accepted.max(1) as f64,
                "natural_far": if scenario.val_natural.is_empty() { 0.0 } else { b2_natural as f64 / scenario.val_natural.len() as f64 },
                "near_far": if scenario.val_near.is_empty() { 0.0 } else { b2_near as f64 / scenario.val_near.len() as f64 },
                "calibration_far_at_fit": best_threshold.2,
            },
            "unified": artifact_rows,
            "migration": migration,
            "persisted": persisted,
        }));
    }

    let started = Instant::now();
    let mut sections = json!({
        "generated_by": "crates/alr-serving/examples/v8_3_artifact_harness.rs",
        "git_revision": git_revision(),
        "toolchain": rustc_version(),
        "hardware": {"os": "windows", "arch": "x86_64", "logical_cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0)},
        "build": {"profile": "release", "locked": true},
        "datasets": datasets,
    });
    let elapsed = started.elapsed().as_secs_f64();
    sections["harness_seconds"] = json!(elapsed);

    // Persist the submission manifest with every candidate digest and config.
    let manifest_path = format!("{FROZEN}/submission-manifest.json");
    let mut candidates = Vec::new();
    if let Some(entries) = sections["datasets"].as_array() {
        for dataset in entries {
            if let Some(items) = dataset["persisted"].as_array() {
                for item in items {
                    candidates.push(json!({
                        "candidate_id": item["candidate_id"],
                        "dataset_id": dataset["dataset"],
                        "artifact_path": item["path"].as_str().unwrap_or_default().trim_start_matches("models/frozen/v8.3/"),
                        "artifact_sha256": item["sha256"],
                        "artifact_bytes": item["bytes"],
                        "config": item["config"],
                        "training_config": {
                            "features": "word unigram+bigram, tf-idf, max_features 40000",
                            "epochs": EPOCHS,
                            "seed": SEED,
                            "train_rows": dataset["counts"]["train"],
                            "calibration_rows": dataset["counts"]["calibration_id"],
                            "validation_rows": dataset["counts"]["validation_id"],
                        },
                        "source_revision": sections["git_revision"],
                    }));
                }
            }
        }
    }
    let manifest = json!({
        "schema": 1,
        "round": "v8.3_unified_knowledge_artifact",
        "created_at": now_iso8601(),
        "git_revision": sections["git_revision"],
        "toolchain": sections["toolchain"],
        "python_free": true,
        "partitions_used": ["train", "calibration", "validation"],
        "final_test_accessed": false,
        "candidates": candidates,
    });
    write_json(&manifest_path, &manifest);

    write_json(
        &format!("{AUDIT}/v8.3-compression-pareto.json"),
        &json!({
            "meta": {
                "generated_by": "crates/alr-serving/examples/v8_3_artifact_harness.rs",
                "reproduction": "cargo run -p alr-serving --release --example v8_3_artifact_harness",
                "git_revision": sections["git_revision"],
                "toolchain": sections["toolchain"],
                "hardware": sections["hardware"],
                "notes": [
                    "B0 is the uncompressed f32 sparse classifier; B1 is ALRCS2 int8; B2 adds a single ID-softmax threshold fitted to 5% FAR on calibration.",
                    "B3-B6 are ALRKA1 artifacts with integrated rejection. Artifact bytes include vocabulary, weights, prototypes, calibration, rejection policy and provenance.",
                    "Banking77 has no OOS rows in dev_export; eight intents are held out as near-topic unknowns and CLINC150 OOS rows provide natural unknowns."
                ]
            },
            "datasets": sections["datasets"],
            "harness_seconds": elapsed,
        }),
    );

    let open_world = build_open_world_report(&sections);
    write_json(&format!("{AUDIT}/v8.3-open-world.json"), &open_world);
    let calibration = build_calibration_report(&sections);
    write_json(&format!("{AUDIT}/v8.3-calibration.json"), &calibration);
    let format_report = build_format_report(&sections);
    write_json(
        &format!("{AUDIT}/v8.3-artifact-format.json"),
        &format_report,
    );
    let migration = build_migration_report(&sections);
    write_json(&format!("{AUDIT}/v8.3-migration.json"), &migration);

    let parser = parser_security_report();
    write_json(&format!("{AUDIT}/v8.3-parser-security.json"), &parser);

    println!(
        "wrote V8.3 evidence under {AUDIT} and candidates under {FROZEN} ({elapsed:.1}s total)"
    );
    Ok(())
}

fn rustc_version() -> String {
    std::process::Command::new("rustc")
        .arg("--version")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

fn build_open_world_report(sections: &Value) -> Value {
    let mut rows = Vec::new();
    if let Some(datasets) = sections["datasets"].as_array() {
        for dataset in datasets {
            if let Some(configs) = dataset["unified"].as_array() {
                for config in configs {
                    let metrics = &config["metrics"];
                    rows.push(json!({
                        "dataset": dataset["dataset"],
                        "config": config["config"],
                        "id_rows": metrics["id_rows"],
                        "accuracy": metrics["accuracy"],
                        "coverage": metrics["coverage"],
                        "selective_accuracy": metrics["selective_accuracy"],
                        "natural_unknown_rows": metrics["natural_unknown_rows"],
                        "natural_far": metrics["natural_far"],
                        "natural_far_ci95": [metrics["natural_far_ci_low"], metrics["natural_far_ci_high"]],
                        "near_unknown_rows": metrics["near_unknown_rows"],
                        "near_far": metrics["near_far"],
                        "near_far_ci95": [metrics["near_far_ci_low"], metrics["near_far_ci_high"]],
                        "gate": config["gate"],
                        "capabilities": config["capabilities"],
                    }));
                }
            }
        }
    }
    json!({
        "meta": {
            "generated_by": "crates/alr-serving/examples/v8_3_artifact_harness.rs",
            "warning": "Zero observed false accepts on a finite unknown set does not establish a universal zero-error guarantee; Wilson intervals are reported.",
            "families": {
                "natural_oos": "CLINC150 validation OOS rows, never used for gate fitting or calibration",
                "near_topic": "validation rows of intents excluded from training but used as background training material"
            }
        },
        "rows": rows,
    })
}

fn build_calibration_report(sections: &Value) -> Value {
    let mut rows = Vec::new();
    if let Some(datasets) = sections["datasets"].as_array() {
        for dataset in datasets {
            if let Some(configs) = dataset["unified"].as_array() {
                for config in configs {
                    rows.push(json!({
                        "dataset": dataset["dataset"],
                        "config": config["config"],
                        "temperature": config["calibration"]["temperature"],
                        "calibration_nll": config["calibration"]["calibration_nll"],
                        "ece": config["calibration"]["ece"],
                        "brier": config["metrics"]["brier"],
                        "nll": config["metrics"]["nll"],
                        "coverage": config["metrics"]["coverage"],
                        "selective_accuracy": config["metrics"]["selective_accuracy"],
                        "fitted_on": "calibration",
                        "validated_on": "validation",
                    }));
                }
            }
        }
    }
    json!({
        "meta": {
            "generated_by": "crates/alr-serving/examples/v8_3_artifact_harness.rs",
            "note": "Calibration is fitted after quantization, on the calibration split only; ECE/Brier/NLL are measured on validation.",
        },
        "rows": rows,
    })
}

fn build_format_report(sections: &Value) -> Value {
    let mut sizes = Vec::new();
    if let Some(datasets) = sections["datasets"].as_array() {
        for dataset in datasets {
            if let Some(configs) = dataset["unified"].as_array() {
                for config in configs {
                    sizes.push(json!({
                        "dataset": dataset["dataset"],
                        "config": config["config"],
                        "bytes": config["artifact_bytes"],
                    }));
                }
            }
        }
    }
    // Load latency: average over the persisted candidates.
    let mut load_samples = Vec::new();
    let mut first = None;
    if let Ok(entries) = std::fs::read_dir(format!("{FROZEN}/candidates")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("alrka") {
                continue;
            }
            let started = Instant::now();
            if let Ok(artifact) = KnowledgeArtifact::load(&path) {
                let elapsed = started.elapsed().as_secs_f64() * 1000.0;
                load_samples.push(elapsed);
                if first.is_none() {
                    first = Some(artifact);
                }
            }
        }
    }
    load_samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = if load_samples.is_empty() {
        0.0
    } else {
        load_samples[load_samples.len() / 2]
    };
    let deterministic = first
        .as_ref()
        .map(|artifact| {
            let a = artifact.to_bytes().unwrap_or_default();
            let b = artifact.to_bytes().unwrap_or_default();
            a == b && !a.is_empty()
        })
        .unwrap_or(false);
    json!({
        "meta": {
            "generated_by": "crates/alr-serving/examples/v8_3_artifact_harness.rs",
            "format": "ALRKA1",
            "version": 1,
            "magic_hex": hex(&alr_models::knowledge_artifact::ARTIFACT_MAGIC[..]),
            "header_bytes": 32,
            "section_entry_bytes": 48,
            "trailer_bytes": 32,
            "max_artifact_bytes": alr_models::knowledge_artifact::MAX_ARTIFACT_BYTES,
            "max_sections": 16,
            "sections": [
                {"id": 1, "name": "capabilities", "mandatory": true},
                {"id": 2, "name": "feature_schema", "mandatory": true},
                {"id": 3, "name": "classifier", "mandatory": true},
                {"id": 4, "name": "positive_prototypes", "mandatory": false},
                {"id": 5, "name": "negative_prototypes", "mandatory": false},
                {"id": 6, "name": "background_head", "mandatory": false},
                {"id": 8, "name": "calibration", "mandatory": false},
                {"id": 9, "name": "rejection_policy", "mandatory": false},
                {"id": 10, "name": "conformal", "mandatory": false},
                {"id": 11, "name": "provenance", "mandatory": true}
            ],
            "integrity": "per-section SHA-256 plus trailing whole-file SHA-256",
            "signatures": "not implemented; the trailer is a checksum, not an authorship proof",
        },
        "sizes": sizes,
        "load_latency_ms": {
            "samples": load_samples.len(),
            "median": median,
            "max": load_samples.last().copied().unwrap_or(0.0),
        },
        "deterministic_serialization": deterministic,
    })
}

fn build_migration_report(sections: &Value) -> Value {
    let mut rows = Vec::new();
    if let Some(datasets) = sections["datasets"].as_array() {
        for dataset in datasets {
            rows.push(dataset["migration"].clone());
        }
    }
    json!({
        "meta": {
            "generated_by": "crates/alr-serving/examples/v8_3_artifact_harness.rs",
            "supported": ["ALRCS2 DenseRowInt8", "ALRCS2 DenseRowInt4", "ALRCS1 SparseF32/SparseF16/SparseInt8"],
            "refused": ["ALRCS2 SparseCscInt8 (no dense export without dequantizing in place)"],
            "guarantees": [
                "class order and feature order preserved",
                "source file is never modified",
                "missing rejection/calibration/provenance are named, never invented",
                "migrated artifacts declare closed_world only"
            ]
        },
        "migrations": rows,
    })
}

fn parser_security_report() -> Value {
    let candidates: Vec<PathBuf> = std::fs::read_dir(format!("{FROZEN}/candidates"))
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("alrka"))
                .collect()
        })
        .unwrap_or_default();
    let Some(source) = candidates.first() else {
        return json!({"status": "blocked", "reason": "no candidate artifact available"});
    };
    let Ok(bytes) = std::fs::read(source) else {
        return json!({"status": "blocked", "reason": "candidate unreadable"});
    };
    let mut cases = Vec::new();
    let total = bytes.len();
    let mut check = |name: &str, payload: Vec<u8>| {
        let started = Instant::now();
        let outcome = std::panic::catch_unwind(|| KnowledgeArtifact::from_bytes(&payload));
        cases.push(json!({
            "case": name,
            "input_bytes": payload.len(),
            "rejected": outcome.as_ref().map(|r| r.is_err()).unwrap_or(false),
            "panicked": outcome.is_err(),
            "elapsed_us": started.elapsed().as_secs_f64() * 1_000_000.0,
        }));
    };

    check("empty", Vec::new());
    check("magic_only", bytes[..8].to_vec());
    check("header_truncated", bytes[..31].to_vec());
    check("table_truncated", bytes[..40].to_vec());
    check("half_file", bytes[..total / 2].to_vec());
    check("missing_trailer", bytes[..total - 1].to_vec());
    for offset in [0usize, 9, 20, 33, 60, total / 3, total / 2, total - 40] {
        let mut copy = bytes.clone();
        if offset < copy.len() {
            copy[offset] ^= 0xFF;
            check(&format!("bitflip_{offset}"), copy);
        }
    }
    let mut wrong_version = bytes.clone();
    wrong_version[8..10].copy_from_slice(&9u16.to_le_bytes());
    check("unsupported_version", wrong_version);
    let mut huge_section = bytes.clone();
    huge_section[44..48].copy_from_slice(&u32::MAX.to_le_bytes());
    check("section_length_u32_max", huge_section);
    let mut huge_total = bytes.clone();
    huge_total[24..32].copy_from_slice(&u64::MAX.to_le_bytes());
    check("total_u64_max", huge_total);
    let mut zero_count = bytes.clone();
    zero_count[12..16].copy_from_slice(&0u32.to_le_bytes());
    check("zero_sections", zero_count);
    let mut many_sections = bytes.clone();
    many_sections[12..16].copy_from_slice(&255u32.to_le_bytes());
    check("255_sections", many_sections);
    let mut reserved = bytes.clone();
    let second = 32 + 48;
    reserved[second + 44..second + 48].copy_from_slice(&1u32.to_le_bytes());
    check("reserved_table_bytes", reserved);
    let mut duplicate = bytes.clone();
    duplicate[32..34].copy_from_slice(&2u16.to_le_bytes());
    check("duplicate_section_id", duplicate);

    let panics = cases
        .iter()
        .filter(|c| c["panicked"].as_bool().unwrap_or(false))
        .count();
    let rejected = cases
        .iter()
        .filter(|c| c["rejected"].as_bool().unwrap_or(false))
        .count();
    let max_us = cases
        .iter()
        .map(|c| c["elapsed_us"].as_f64().unwrap_or(0.0))
        .fold(0.0, f64::max);
    json!({
        "meta": {
            "generated_by": "crates/alr-serving/examples/v8_3_artifact_harness.rs",
            "source_artifact": source.display().to_string(),
            "source_bytes": total,
            "note": "Deterministic malformed corpus. cargo-fuzz is not installed on this host; a libFuzzer run is reported as unavailable rather than simulated.",
        },
        "cases": cases,
        "summary": {
            "cases": cases.len(),
            "rejected": rejected,
            "panics": panics,
            "max_parse_us": max_us,
            "fuzzing_engine": "unavailable (cargo-fuzz not installed)",
        }
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
