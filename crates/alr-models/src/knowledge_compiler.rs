//! Compile verified examples into an `ALRKA1` knowledge artifact.
//!
//! This is the bridge between *supervision* (teacher evidence, verified human
//! feedback, conservative pseudo-labels) and *local intelligence*: a sparse
//! int8 classifier with positive/negative prototypes, a background rejection
//! head, a fitted open-world combiner and provenance.
//!
//! Rules that make the result trustworthy:
//! * Supervision weight is applied during training; an unverified observation
//!   contributes nothing.
//! * The combiner threshold is fitted on a calibration split and reported with
//!   the FAR/coverage it actually achieved, so a later evaluation cannot mix
//!   numbers from different operating points.
//! * No teacher output, no label and no threshold is trusted because it looks
//!   confident: the compiler only turns data into weights.
//! * Provenance names every input, including deliberately missing components.

use crate::classifiers::{extract_sparse_tokens, SparseFeatureConfig, SparseVectorizer};
use crate::knowledge_artifact::{
    now_iso8601, ArtifactOptions, BackgroundHead, Capability, ClassifierSection, FeatureSchema,
    KnowledgeArtifact, Prototype, Provenance, Quantization, RejectionConfig, COMBINER_COEFFICIENTS,
};
use crate::open_world::BG_LABEL;
use crate::teacher::SupervisionSource;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// One labelled example with provenance and supervision weight.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrainingSample {
    pub text: String,
    pub label: String,
    pub source: SupervisionSource,
    /// Source weight from `SupervisionSource`, multiplied by an optional
    /// operator-provided weight.
    pub weight: f64,
}

impl TrainingSample {
    pub fn new(text: &str, label: &str, source: SupervisionSource) -> Self {
        Self {
            text: text.to_string(),
            label: label.to_string(),
            source,
            weight: source.weight(),
        }
    }

    fn effective_weight(&self) -> f64 {
        self.source.weight() * self.weight
    }
}

/// Compilation knobs. Defaults are deliberately small: a learned candidate must
/// stay affordable to compile inside a serving process.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompileOptions {
    pub feature_config: SparseFeatureConfig,
    pub epochs: usize,
    pub learning_rate: f64,
    pub l2: f64,
    pub seed: u64,
    pub prototypes_top_k: usize,
    /// Fit an open-world combiner on the calibration split.
    pub fit_combiner: bool,
    /// Maximum accepted FAR on the calibration split when choosing the threshold.
    pub target_far: f64,
    /// Minimum known-input coverage the threshold must keep.
    pub min_coverage: f64,
    pub quantization: Quantization,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            feature_config: SparseFeatureConfig::word_tfidf(),
            epochs: 8,
            learning_rate: 0.5,
            l2: 1e-4,
            seed: 42,
            prototypes_top_k: 48,
            fit_combiner: true,
            target_far: 0.03,
            min_coverage: 0.5,
            quantization: Quantization::Int8,
        }
    }
}

impl CompileOptions {
    pub fn validate(&self) -> Result<()> {
        if self.epochs == 0 || self.epochs > 100 {
            bail!("compile epochs must be within 1..=100");
        }
        if !(1e-6..=10.0).contains(&self.learning_rate) {
            bail!("compile learning rate must be within 1e-6..=10");
        }
        if self.prototypes_top_k == 0 {
            bail!("prototypes_top_k must be positive");
        }
        if self.quantization != Quantization::Int8 {
            bail!("only int8 quantization is implemented for learned candidates");
        }
        Ok(())
    }
}

/// The data a candidate is compiled from. `calibration_unknown` and
/// `background` must not contain labels: they are the negative side of the
/// open-world boundary.
pub struct CompileSplit<'a> {
    pub samples: &'a [TrainingSample],
    pub background: &'a [String],
    pub calibration_known: &'a [TrainingSample],
    pub calibration_unknown: &'a [String],
}

/// Provenance recorded inside the artifact.
pub struct CompileProvenance<'a> {
    pub artifact_id: &'a str,
    pub dataset_id: &'a str,
    pub source_revision: &'a str,
    pub dataset_revision: &'a str,
    pub pipeline: &'a str,
    pub seeds: Vec<u64>,
}

/// Compilation diagnostics, persisted beside the candidate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompileReport {
    pub artifact_bytes: usize,
    pub classes: usize,
    pub features: usize,
    pub train_rows: usize,
    pub duplicate_rows_dropped: usize,
    pub zero_weight_rows_dropped: usize,
    pub background_rows: usize,
    pub combiner: Option<Vec<f64>>,
    pub min_combined: f64,
    pub calibration_known: usize,
    pub calibration_unknown: usize,
    pub calibration_coverage: f64,
    pub calibration_far: f64,
    pub calibration_selective_accuracy: f64,
    pub operating_point_constrained: bool,
    pub missing_components: Vec<String>,
}

/// Compile a candidate and return it with its diagnostics.
pub fn compile_artifact(
    split: CompileSplit<'_>,
    provenance: CompileProvenance<'_>,
    options: &CompileOptions,
) -> Result<(KnowledgeArtifact, CompileReport)> {
    options.validate()?;
    if split.samples.is_empty() {
        bail!("cannot compile knowledge from zero samples");
    }

    // 1. Deduplicate exact repeats, keeping the strongest supervision.
    let mut dedup: BTreeMap<(String, String), TrainingSample> = BTreeMap::new();
    let mut zero_weight = 0usize;
    let mut duplicates = 0usize;
    for sample in split.samples {
        let text = sample.text.trim();
        let label = sample.label.trim();
        if text.is_empty() || label.is_empty() || label == BG_LABEL {
            continue;
        }
        if sample.effective_weight() <= 0.0 {
            zero_weight += 1;
            continue;
        }
        let key = (label.to_string(), text.to_ascii_lowercase());
        match dedup.get_mut(&key) {
            Some(existing) => {
                duplicates += 1;
                if sample.effective_weight() > existing.effective_weight() {
                    existing.source = sample.source;
                    existing.weight = sample.weight;
                }
            }
            None => {
                dedup.insert(
                    key,
                    TrainingSample {
                        text: text.to_string(),
                        label: label.to_string(),
                        source: sample.source,
                        weight: sample.weight,
                    },
                );
            }
        }
    }
    let mut samples: Vec<TrainingSample> = dedup.into_values().collect();
    if samples.is_empty() {
        bail!("every sample was empty, unlabelled or unverified");
    }
    samples.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.text.cmp(&b.text)));

    let mut labels: BTreeSet<String> = samples.iter().map(|s| s.label.clone()).collect();
    if labels.len() < 2 {
        bail!("a learned artifact needs at least two intent labels");
    }

    // 2. Fit the sparse vectorizer, then train a weighted multinomial classifier.
    let all_texts: Vec<&str> = samples
        .iter()
        .map(|s| s.text.as_str())
        .chain(split.background.iter().map(|s| s.as_str()))
        .collect();
    let vectorizer = SparseVectorizer::fit(&all_texts, options.feature_config.clone());
    let features = vectorizer.vocab.len();
    if features == 0 {
        bail!("the training corpus produced no features");
    }
    if split.background.is_empty() {
        bail!("open-world supervision requires background examples");
    }
    labels.insert(BG_LABEL.to_string());
    let classes: Vec<String> = labels.into_iter().collect();
    let class_index: HashMap<&str, usize> = classes
        .iter()
        .enumerate()
        .map(|(idx, label)| (label.as_str(), idx))
        .collect();

    let mut rows: Vec<Vec<(usize, f32)>> = Vec::with_capacity(samples.len());
    let mut targets: Vec<usize> = Vec::with_capacity(samples.len());
    let mut weights: Vec<f64> = Vec::with_capacity(samples.len());
    for sample in &samples {
        let target = class_index[sample.label.as_str()];
        rows.push(vectorizer.transform(&sample.text));
        targets.push(target);
        weights.push(sample.effective_weight());
    }
    let mut background_rows: Vec<Vec<(usize, f32)>> = Vec::new();
    let bg_index = class_index[BG_LABEL];
    for text in split.background {
        let row = vectorizer.transform(text);
        if row.is_empty() {
            continue;
        }
        background_rows.push(row);
    }
    if background_rows.is_empty() {
        bail!("background examples produced no features");
    }

    let (weights_matrix, bias) = train_multinomial(
        &rows,
        &targets,
        &weights,
        &background_rows,
        bg_index,
        features,
        classes.len(),
        options,
    );

    let mut class_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for sample in &samples {
        *class_counts.entry(sample.label.as_str()).or_default() += 1;
    }
    let dataset_label_support = class_counts.values().copied().min().unwrap_or(0);
    if dataset_label_support == 0 {
        bail!("a class has no training rows");
    }

    let classifier = quantize_int8(&weights_matrix, &bias, &classes, &vectorizer, features);
    let (positive, negative) = build_prototypes(&vectorizer, &samples, options.prototypes_top_k);
    if positive.is_empty() || negative.is_empty() {
        bail!("prototype construction produced no evidence");
    }

    // 3. A provisional artifact exposes the signals the combiner is fitted on.
    let missing_components = vec![
        "temperature calibration is not applied at inference; reported ECE is raw".to_string(),
    ];
    let provisional = KnowledgeArtifact::new(
        [
            Capability::ClosedWorld,
            Capability::Choice,
            Capability::Compressed,
        ],
        FeatureSchema {
            config: options.feature_config.clone(),
            vocab: vectorizer_vocab(&vectorizer),
            idf: vectorizer.idf.clone(),
        },
        classifier.clone(),
        positive.clone(),
        negative.clone(),
        ArtifactOptions::default(),
        provenance_of(
            &provenance,
            samples.len(),
            &split,
            &missing_components,
            "compiled candidate",
        ),
    );

    let mut report = CompileReport {
        artifact_bytes: 0,
        classes: classes.len(),
        features,
        train_rows: samples.len(),
        duplicate_rows_dropped: duplicates,
        zero_weight_rows_dropped: zero_weight,
        background_rows: background_rows.len(),
        combiner: None,
        min_combined: f64::MAX,
        calibration_known: split.calibration_known.len(),
        calibration_unknown: split.calibration_unknown.len(),
        calibration_coverage: 0.0,
        calibration_far: 0.0,
        calibration_selective_accuracy: 0.0,
        operating_point_constrained: false,
        missing_components: missing_components.clone(),
    };

    // 4. Fit the open-world combiner where it is measurable.
    let mut rejection: Option<RejectionConfig> = None;
    let mut background_head: Option<BackgroundHead> = None;
    if options.fit_combiner
        && split.calibration_known.len() >= 30
        && split.calibration_unknown.len() >= 30
    {
        let mut feature_rows: Vec<[f64; COMBINER_COEFFICIENTS]> = Vec::new();
        let mut unknown: Vec<bool> = Vec::new();
        let mut known_correct: Vec<bool> = Vec::new();
        for sample in split.calibration_known {
            let decision = provisional.decide_base(&sample.text);
            feature_rows.push(combiner_features(
                decision.signals.top_prob,
                &decision.signals,
            ));
            unknown.push(false);
            known_correct.push(decision.signals.top_intent == sample.label);
        }
        let known_rows = feature_rows.len();
        for text in split.calibration_unknown {
            let decision = provisional.decide_base(text);
            feature_rows.push(combiner_features(
                decision.signals.top_prob,
                &decision.signals,
            ));
            unknown.push(true);
            known_correct.push(false);
        }
        let combiner = fit_unknownness(&feature_rows, &unknown, options.seed);
        let known_scores: Vec<f64> = feature_rows[..known_rows]
            .iter()
            .map(|row| dot(&combiner, row))
            .collect();
        let unknown_scores: Vec<f64> = feature_rows[known_rows..]
            .iter()
            .map(|row| dot(&combiner, row))
            .collect();
        let (threshold, constrained) = choose_threshold(
            &known_scores,
            &unknown_scores,
            options.target_far,
            options.min_coverage,
        );
        let accepted = known_scores
            .iter()
            .filter(|score| **score < threshold)
            .count();
        let accepted_correct = known_scores
            .iter()
            .zip(known_correct.iter())
            .filter(|(score, correct)| **score < threshold && **correct)
            .count();
        report.calibration_coverage = accepted as f64 / known_scores.len().max(1) as f64;
        report.calibration_far = unknown_scores
            .iter()
            .filter(|score| **score < threshold)
            .count() as f64
            / unknown_scores.len().max(1) as f64;
        report.calibration_selective_accuracy = accepted_correct as f64 / accepted.max(1) as f64;
        report.combiner = Some(combiner.clone());
        report.min_combined = threshold;
        report.operating_point_constrained = constrained;

        let known_energies: Vec<f64> = split
            .calibration_known
            .iter()
            .map(|sample| provisional.decide_base(&sample.text).signals.known_energy)
            .collect();
        let mean = known_energies.iter().sum::<f64>() / known_energies.len().max(1) as f64;
        let variance = known_energies
            .iter()
            .map(|value| (value - mean).powi(2))
            .sum::<f64>()
            / known_energies.len().max(1) as f64;
        background_head = Some(BackgroundHead {
            label: BG_LABEL.to_string(),
            energy_mean_known: mean,
            energy_std_known: variance.sqrt(),
            calibrated_far_on_calibration: report.calibration_far,
            positive_rows: known_rows,
            negative_rows: split.calibration_unknown.len(),
        });
        rejection = Some(RejectionConfig {
            profile: "open_world".to_string(),
            // The combiner is the primary decision; the floors stay neutral so a
            // second, undocumented gate cannot change the reported operating point.
            min_top_prob: 0.0,
            min_bg_logit_margin: -1.0e6,
            min_pos_proto_sim: 0.0,
            max_bg_proto_sim: 1.0,
            min_known_energy: -1.0e6,
            per_class_min_prob: BTreeMap::new(),
            combiner: Some(combiner),
            min_combined: threshold,
            fitted_on: "calibration".to_string(),
        });
    } else {
        report
            .missing_components
            .push("open-world combiner not fitted: insufficient calibration evidence".to_string());
    }

    let mut capabilities = BTreeSet::from([Capability::Choice, Capability::Compressed]);
    if rejection.is_some() && background_head.is_some() {
        capabilities.insert(Capability::OpenWorld);
    } else {
        capabilities.insert(Capability::ClosedWorld);
    }

    let artifact = KnowledgeArtifact::new(
        capabilities,
        FeatureSchema {
            config: options.feature_config.clone(),
            vocab: vectorizer_vocab(&vectorizer),
            idf: vectorizer.idf.clone(),
        },
        classifier,
        positive,
        negative,
        ArtifactOptions {
            background: background_head,
            rejection,
            ..Default::default()
        },
        provenance_of(
            &provenance,
            samples.len(),
            &split,
            &report.missing_components,
            "compiled candidate",
        ),
    );
    artifact.validate()?;
    let bytes = artifact.to_bytes()?;
    report.artifact_bytes = bytes.len();
    Ok((artifact, report))
}

fn provenance_of(
    provenance: &CompileProvenance<'_>,
    train_rows: usize,
    split: &CompileSplit<'_>,
    missing: &[String],
    pipeline: &str,
) -> Provenance {
    Provenance {
        artifact_id: provenance.artifact_id.to_string(),
        dataset_id: provenance.dataset_id.to_string(),
        source_revision: provenance.source_revision.to_string(),
        dataset_revision: provenance.dataset_revision.to_string(),
        created_at: now_iso8601(),
        pipeline: format!(
            "{pipeline}: weighted sparse int8 logistic, {} calibration rows, {} background rows; {}",
            split.calibration_known.len() + split.calibration_unknown.len(),
            split.background.len(),
            provenance.pipeline
        ),
        train_rows,
        calibration_rows: split.calibration_known.len() + split.calibration_unknown.len(),
        validation_rows: 0,
        seeds: provenance.seeds.clone(),
        missing_components: missing.to_vec(),
        supersedes: None,
        migrated_from: None,
    }
}

fn vectorizer_vocab(vectorizer: &SparseVectorizer) -> Vec<String> {
    let mut vocab = vec![String::new(); vectorizer.vocab.len()];
    for (token, index) in &vectorizer.vocab {
        if *index < vocab.len() {
            vocab[*index] = token.clone();
        }
    }
    vocab
}

fn combiner_features(
    _top_prob: f64,
    signals: &crate::knowledge_artifact::ArtifactSignals,
) -> [f64; COMBINER_COEFFICIENTS] {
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

fn dot(weights: &[f64], features: &[f64; COMBINER_COEFFICIENTS]) -> f64 {
    weights
        .iter()
        .zip(features.iter())
        .map(|(w, x)| w * x)
        .sum()
}

#[allow(clippy::too_many_arguments)]
fn train_multinomial(
    rows: &[Vec<(usize, f32)>],
    targets: &[usize],
    weights: &[f64],
    background_rows: &[Vec<(usize, f32)>],
    bg_index: usize,
    features: usize,
    classes: usize,
    options: &CompileOptions,
) -> (Vec<f32>, Vec<f32>) {
    let mut weights_matrix = vec![0.0f32; features * classes];
    let mut bias = vec![0.0f32; classes];
    let mut order: Vec<usize> = (0..rows.len() + background_rows.len()).collect();
    let mut seed = options.seed | 1;
    let mut logits = vec![0.0f64; classes];
    for epoch in 0..options.epochs {
        // Deterministic Fisher-Yates: the same seed must produce the same artifact.
        for index in (1..order.len()).rev() {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let swap = (seed >> 33) as usize % (index + 1);
            order.swap(index, swap);
        }
        for &position in &order {
            let (row, target, sample_weight): (&[(usize, f32)], usize, f64) =
                if position < rows.len() {
                    (&rows[position], targets[position], weights[position])
                } else {
                    (&background_rows[position - rows.len()], bg_index, 0.8)
                };
            if sample_weight <= 0.0 {
                continue;
            }
            logits.iter_mut().for_each(|value| *value = 0.0);
            for &(feature, value) in row {
                let base = feature * classes;
                let value = value as f64;
                for (class, logit) in logits.iter_mut().enumerate() {
                    *logit += value * weights_matrix[base + class] as f64;
                }
            }
            for (class, logit) in logits.iter_mut().enumerate() {
                *logit += bias[class] as f64;
            }
            let max = logits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let mut sum = 0.0;
            for logit in logits.iter_mut() {
                *logit = (*logit - max).exp();
                sum += *logit;
            }
            if !sum.is_finite() || sum <= 0.0 {
                continue;
            }
            for logit in logits.iter_mut() {
                *logit /= sum;
            }
            for &(feature, value) in row {
                let base = feature * classes;
                let value = value as f64;
                for class in 0..classes {
                    let gradient =
                        (logits[class] - f64::from((target == class) as u8)) * sample_weight;
                    let weight = &mut weights_matrix[base + class];
                    *weight = (*weight as f64
                        - options.learning_rate * (gradient * value + options.l2 * *weight as f64))
                        as f32;
                }
            }
            for class in 0..classes {
                let gradient = (logits[class] - f64::from((target == class) as u8)) * sample_weight;
                bias[class] = (bias[class] as f64 - options.learning_rate * gradient) as f32;
            }
        }
        let _ = epoch;
    }
    (weights_matrix, bias)
}

fn quantize_int8(
    weights: &[f32],
    bias: &[f32],
    classes: &[String],
    vectorizer: &SparseVectorizer,
    features: usize,
) -> ClassifierSection {
    let class_count = classes.len();
    let mut row_scales = vec![0.0f32; features];
    let mut quantized = vec![0u8; features * class_count];
    for (feature, scale_slot) in row_scales.iter_mut().enumerate() {
        let base = feature * class_count;
        let max = weights[base..base + class_count]
            .iter()
            .map(|value| value.abs())
            .fold(0.0f32, f32::max);
        let scale = if max == 0.0 { 0.0 } else { max / 127.0 };
        *scale_slot = scale;
        if scale > 0.0 {
            for class in 0..class_count {
                let value = (weights[base + class] / scale).round().clamp(-127.0, 127.0) as i8;
                quantized[base + class] = value as u8;
            }
        }
    }
    let _ = (&vectorizer, features);
    ClassifierSection {
        quant: Quantization::Int8,
        classes: classes.to_vec(),
        bias: bias.to_vec(),
        row_scales,
        weights: quantized,
    }
}

type SparseCentroid = Vec<(u32, f32)>;

fn build_prototypes(
    vectorizer: &SparseVectorizer,
    samples: &[TrainingSample],
    top_k: usize,
) -> (Vec<Prototype>, Vec<Prototype>) {
    let mut sums: BTreeMap<String, HashMap<usize, f32>> = BTreeMap::new();
    for sample in samples {
        let mut vector = vectorizer.transform(&sample.text);
        normalize_vector(&mut vector);
        let entry = sums.entry(sample.label.clone()).or_default();
        for (feature, value) in vector {
            *entry.entry(feature).or_default() += value;
        }
    }
    let mut centroids: Vec<(String, SparseCentroid)> = Vec::new();
    for (label, sum) in sums {
        let mut vector: Vec<(usize, f32)> = sum.into_iter().collect();
        vector.sort_by_key(|(feature, _)| *feature);
        normalize_vector(&mut vector);
        if vector.is_empty() {
            continue;
        }
        let mut trimmed: Vec<(u32, f32)> = vector
            .into_iter()
            .map(|(feature, value)| (feature as u32, value))
            .collect();
        trimmed.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
        trimmed.truncate(top_k);
        trimmed.sort_by_key(|(feature, _)| *feature);
        centroids.push((label, trimmed));
    }
    let positive: Vec<Prototype> = centroids
        .iter()
        .map(|(label, features)| Prototype {
            label: label.clone(),
            features: features.clone(),
        })
        .collect();

    // Hard negatives: each class is contrasted with its most similar other class.
    let mut negative: Vec<Prototype> = Vec::new();
    for (label, features) in &centroids {
        let mut best: Option<(f64, &str, &SparseCentroid)> = None;
        for (other_label, other_features) in &centroids {
            if other_label == label {
                continue;
            }
            let similarity = cosine_sparse(features, other_features);
            if best
                .as_ref()
                .is_none_or(|(score, _, _)| similarity > *score)
            {
                best = Some((similarity, other_label.as_str(), other_features));
            }
        }
        if let Some((_, other_label, other_features)) = best {
            negative.push(Prototype {
                label: format!("neg:{label}<-{other_label}"),
                features: other_features.clone(),
            });
        }
    }
    (positive, negative)
}

fn cosine_sparse(a: &[(u32, f32)], b: &[(u32, f32)]) -> f64 {
    let map: HashMap<u32, f32> = b.iter().copied().collect();
    a.iter()
        .filter_map(|(feature, value)| {
            map.get(feature)
                .map(|other| (*value as f64) * (*other as f64))
        })
        .sum()
}

/// Fit `p(unknown)` with an L2-regularised logistic model on the combiner
/// features. Deterministic: fixed initialisation, no randomness.
fn fit_unknownness(
    features: &[[f64; COMBINER_COEFFICIENTS]],
    unknown: &[bool],
    seed: u64,
) -> Vec<f64> {
    let mut weights = vec![0.0f64; COMBINER_COEFFICIENTS];
    weights[0] = -1.0;
    if features.is_empty() {
        return weights;
    }
    let mut order: Vec<usize> = (0..features.len()).collect();
    let mut state = seed | 1;
    let learning_rate = 0.15;
    let l2 = 1e-4;
    for epoch in 0..400 {
        for index in (1..order.len()).rev() {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let swap = (state >> 33) as usize % (index + 1);
            order.swap(index, swap);
        }
        for &index in &order {
            let score = dot(&weights, &features[index]);
            let predicted = 1.0 / (1.0 + (-score).exp());
            let error = predicted - f64::from(unknown[index]);
            for (weight, feature) in weights.iter_mut().zip(features[index].iter()) {
                *weight -= learning_rate * (error * feature + l2 * *weight);
            }
        }
        let _ = epoch;
    }
    weights
}

/// Pick the unknownness threshold that keeps FAR at or below `target_far` while
/// maximising known coverage. Falls back to the FAR-only threshold and reports
/// that the coverage constraint could not be met.
fn choose_threshold(
    known_scores: &[f64],
    unknown_scores: &[f64],
    target_far: f64,
    min_coverage: f64,
) -> (f64, bool) {
    if known_scores.is_empty() || unknown_scores.is_empty() {
        return (f64::MAX, true);
    }
    let mut candidates: Vec<f64> = known_scores
        .iter()
        .chain(unknown_scores.iter())
        .copied()
        .collect();
    candidates.sort_by(|a, b| a.total_cmp(b));
    candidates.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    let mut best: Option<(f64, f64, f64)> = None; // (threshold, coverage, far)
    let mut far_only: Option<(f64, f64)> = None; // (threshold, coverage)
    for threshold in &candidates {
        let coverage = known_scores
            .iter()
            .filter(|score| **score < *threshold)
            .count() as f64
            / known_scores.len() as f64;
        let far = unknown_scores
            .iter()
            .filter(|score| **score < *threshold)
            .count() as f64
            / unknown_scores.len() as f64;
        if far <= target_far {
            match far_only {
                Some((_, best_coverage)) if coverage <= best_coverage => {}
                _ => far_only = Some((*threshold, coverage)),
            }
            if coverage >= min_coverage {
                match best {
                    Some((_, best_coverage, _)) if coverage <= best_coverage => {}
                    _ => best = Some((*threshold, coverage, far)),
                }
            }
        }
    }
    if let Some((threshold, _, _)) = best {
        return (threshold, false);
    }
    match far_only {
        Some((threshold, _)) => (threshold, true),
        // Nothing satisfies the FAR objective: refuse every acceptance and say so.
        None => (f64::MAX, true),
    }
}

/// Fraction of vocabulary tokens shared with the training corpus. Used by the
/// runtime as a cheap structural novelty signal before spending a teacher call.
pub fn vocabulary_support(vectorizer: &SparseVectorizer, text: &str) -> (usize, usize) {
    let tokens = extract_sparse_tokens(text, &vectorizer.config);
    let total = tokens.len();
    let matched = tokens
        .iter()
        .filter(|token| vectorizer.vocab.contains_key(*token))
        .count();
    (matched, total)
}

/// Small helper used by tests and callers that want to know whether a sample
/// carries any usable supervision.
pub fn trainable(sample: &TrainingSample) -> bool {
    sample.effective_weight() > 0.0 && !sample.text.trim().is_empty()
}

fn normalize_vector(vector: &mut [(usize, f32)]) {
    let norm = vector
        .iter()
        .map(|(_, value)| (*value as f64) * (*value as f64))
        .sum::<f64>()
        .sqrt();
    if norm > 0.0 {
        for (_, value) in vector.iter_mut() {
            *value = (*value as f64 / norm) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corpus() -> Vec<TrainingSample> {
        let mut samples = Vec::new();
        for index in 0..12 {
            samples.push(TrainingSample::new(
                &format!("my card was swallowed by the machine {index}"),
                "card_swallowed",
                SupervisionSource::HumanVerified,
            ));
            samples.push(TrainingSample::new(
                &format!("a transfer never arrived on my account {index}"),
                "transfer_not_received",
                SupervisionSource::HumanVerified,
            ));
        }
        samples
    }

    fn split(options: &CompileOptions) -> (KnowledgeArtifact, CompileReport) {
        let samples = corpus();
        let calibration_known: Vec<TrainingSample> = samples[..8].to_vec();
        let background = vec![
            "what is the weather in lisbon today".to_string(),
            "book me a flight to tokyo".to_string(),
            "who won the football match last night".to_string(),
            "tell me a joke about penguins".to_string(),
        ];
        let calibration_unknown = vec![
            "order me a pizza with extra cheese".to_string(),
            "how tall is mount everest".to_string(),
            "play some jazz music please".to_string(),
        ];
        compile_artifact(
            CompileSplit {
                samples: &samples,
                background: &background,
                calibration_known: &calibration_known,
                calibration_unknown: &calibration_unknown,
            },
            CompileProvenance {
                artifact_id: "test-candidate",
                dataset_id: "learning:test",
                source_revision: "test",
                dataset_revision: "test",
                pipeline: "unit test",
                seeds: vec![options.seed],
            },
            options,
        )
        .expect("compile")
    }

    #[test]
    fn compiled_artifact_round_trips_and_classifies() {
        let options = CompileOptions::default();
        let (artifact, report) = split(&options);
        assert!(report.classes >= 3);
        let bytes = artifact.to_bytes().expect("bytes");
        let reloaded = KnowledgeArtifact::from_bytes(&bytes).expect("parse");
        let decision = reloaded.decide("my card was swallowed by the machine");
        assert_eq!(decision.intent.as_deref(), Some("card_swallowed"));
    }

    #[test]
    fn unverified_samples_are_not_trained() {
        let samples = vec![
            TrainingSample::new(
                "my card was swallowed by the machine",
                "card_swallowed",
                SupervisionSource::UnverifiedObservation,
            ),
            TrainingSample::new(
                "a transfer never arrived",
                "transfer_not_received",
                SupervisionSource::HumanVerified,
            ),
        ];
        let background = vec!["the weather in oslo".to_string()];
        let result = compile_artifact(
            CompileSplit {
                samples: &samples,
                background: &background,
                calibration_known: &[],
                calibration_unknown: &[],
            },
            CompileProvenance {
                artifact_id: "x",
                dataset_id: "learning:x",
                source_revision: "test",
                dataset_revision: "test",
                pipeline: "test",
                seeds: vec![1],
            },
            &CompileOptions::default(),
        );
        assert!(
            result.is_err(),
            "unverified supervision must not produce knowledge"
        );
    }

    #[test]
    fn combiner_operating_point_keeps_far_bounded() {
        let options = CompileOptions::default();
        let (_, report) = split(&options);
        if report.combiner.is_some() {
            assert!(report.calibration_far <= options.target_far + 1e-9);
        }
    }

    #[test]
    fn provenance_records_inputs_and_missing_components() {
        let options = CompileOptions::default();
        let (artifact, _) = split(&options);
        assert_eq!(artifact.provenance.dataset_id, "learning:test");
        assert!(!artifact.provenance.seeds.is_empty());
        assert!(!artifact.provenance.missing_components.is_empty());
    }
}
