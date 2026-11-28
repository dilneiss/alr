//! Pure-Rust CPU classifiers, feature extractors, distillation students, and active learning.
//!
//! Designed for V5 external evaluation and runtime compilation:
//! * Sparse word unigram/bigram, character n-gram, masked, and numeric features.
//! * Regularized multinomial logistic regression (sparse & dense, plus soft-target distillation).
//! * Nearest-example k-NN (k = 1, 3, 5, 10) with margin & novelty abstention.
//! * Multi-prototype spherical k-means++ with prototype consolidation & negative boundaries.
//! * Compact 1-hidden-layer MLP over frozen embeddings.
//! * Hybrid sparse + dense feature fusion with channel ablations.
//! * Active learning query selection strategies.

use crate::learner::mask_entities;
use crate::simd::SimdFeatureVectorizer;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Feature configuration for sparse text models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SparseFeatureMode {
    WordUnigramBigram,
    CharNgram3To5,
    WordAndChar,
    WordCharMaskedNumeric,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SparseFeatureConfig {
    pub mode: SparseFeatureMode,
    pub sublinear_tf: bool,
    pub use_idf: bool,
    pub min_df: usize,
    pub max_features: usize,
    pub use_entity_masking: bool,
    pub dual_raw_and_masked: bool,
    pub include_numeric_stats: bool,
}

impl Default for SparseFeatureConfig {
    fn default() -> Self {
        Self {
            mode: SparseFeatureMode::WordUnigramBigram,
            sublinear_tf: true,
            use_idf: true,
            min_df: 1,
            max_features: 40_000,
            use_entity_masking: false,
            dual_raw_and_masked: false,
            include_numeric_stats: false,
        }
    }
}

impl SparseFeatureConfig {
    pub fn word_tfidf() -> Self {
        Self::default()
    }

    pub fn char_ngram_tfidf() -> Self {
        Self {
            mode: SparseFeatureMode::CharNgram3To5,
            ..Self::default()
        }
    }

    pub fn word_and_char_student() -> Self {
        Self {
            mode: SparseFeatureMode::WordAndChar,
            max_features: 60_000,
            ..Self::default()
        }
    }

    pub fn hybrid_sparse_masked() -> Self {
        Self {
            mode: SparseFeatureMode::WordCharMaskedNumeric,
            max_features: 60_000,
            use_entity_masking: true,
            dual_raw_and_masked: true,
            include_numeric_stats: true,
            ..Self::default()
        }
    }
}

/// Fitted vocabulary + IDF weights for sparse vectorization.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SparseVectorizer {
    pub config: SparseFeatureConfig,
    pub vocab: BTreeMap<String, usize>,
    pub idf: Vec<f32>,
}

impl SparseVectorizer {
    pub fn fit(texts: &[&str], config: SparseFeatureConfig) -> Self {
        let mut df: BTreeMap<String, usize> = BTreeMap::new();
        for text in texts {
            let tokens = extract_sparse_tokens(text, &config);
            let unique: BTreeSet<String> = tokens.into_iter().collect();
            for tok in unique {
                *df.entry(tok).or_default() += 1;
            }
        }
        let n_docs = texts.len().max(1) as f32;
        let mut entries: Vec<(String, usize)> = df
            .into_iter()
            .filter(|(_, count)| *count >= config.min_df)
            .collect();
        // Deterministic ordering: highest DF first, then lexicographical.
        entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        if entries.len() > config.max_features {
            entries.truncate(config.max_features);
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));

        let mut vocab = BTreeMap::new();
        let mut idf = Vec::with_capacity(entries.len());
        for (idx, (tok, count)) in entries.into_iter().enumerate() {
            vocab.insert(tok, idx);
            let weight = if config.use_idf {
                ((1.0 + n_docs) / (1.0 + count as f32)).ln() + 1.0
            } else {
                1.0
            };
            idf.push(weight);
        }
        Self { config, vocab, idf }
    }

    pub fn num_features(&self) -> usize {
        self.vocab.len()
    }

    /// Transform text into an L2-normalized sorted sparse `(col_idx, weight)` vector.
    pub fn transform(&self, text: &str) -> Vec<(usize, f32)> {
        self.transform_with_support(text).0
    }

    /// Transform text and return `(sparse_vec, matched_token_fraction, total_extracted_tokens)`.
    pub fn transform_with_support(&self, text: &str) -> (Vec<(usize, f32)>, f64, usize) {
        let tokens = extract_sparse_tokens(text, &self.config);
        let total_tokens = tokens.len();
        let mut matched_tokens = 0usize;
        let mut counts: HashMap<usize, f32> = HashMap::new();
        for tok in tokens {
            if let Some(&idx) = self.vocab.get(&tok) {
                matched_tokens += 1;
                *counts.entry(idx).or_default() += 1.0;
            }
        }
        let mut vec: Vec<(usize, f32)> = counts
            .into_iter()
            .map(|(idx, tf)| {
                let tf_w = if self.config.sublinear_tf && tf > 0.0 {
                    1.0 + tf.ln()
                } else {
                    tf
                };
                (idx, tf_w * self.idf[idx])
            })
            .collect();
        vec.sort_by_key(|(idx, _)| *idx);
        let norm = vec.iter().map(|(_, v)| v * v).sum::<f32>().sqrt();
        if norm > 1e-12 {
            for (_, v) in &mut vec {
                *v /= norm;
            }
        }
        let support_frac = if total_tokens == 0 {
            0.0
        } else {
            matched_tokens as f64 / total_tokens as f64
        };
        (vec, support_frac, total_tokens)
    }
}

fn tokenize_words_simple(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn push_word_unigrams_bigrams(text: &str, prefix: &str, out: &mut Vec<String>) {
    let words = tokenize_words_simple(text);
    for w in &words {
        out.push(format!("{prefix}w:{w}"));
    }
    for pair in words.windows(2) {
        out.push(format!("{prefix}b:{}_{}", pair[0], pair[1]));
    }
}

fn push_char_wb_ngrams(text: &str, min_n: usize, max_n: usize, out: &mut Vec<String>) {
    for word in tokenize_words_simple(text) {
        let padded: Vec<char> = std::iter::once(' ')
            .chain(word.chars())
            .chain(std::iter::once(' '))
            .collect();
        for n in min_n..=max_n {
            if padded.len() < n {
                continue;
            }
            for win in padded.windows(n) {
                let mut s = String::with_capacity(n + 2);
                s.push_str("c:");
                for &ch in win {
                    s.push(ch);
                }
                out.push(s);
            }
        }
    }
}

pub fn extract_sparse_tokens(text: &str, config: &SparseFeatureConfig) -> Vec<String> {
    let mut tokens = Vec::new();
    let raw_or_masked = if config.use_entity_masking && !config.dual_raw_and_masked {
        mask_entities(text)
    } else {
        text.to_string()
    };

    match config.mode {
        SparseFeatureMode::WordUnigramBigram => {
            push_word_unigrams_bigrams(&raw_or_masked, "", &mut tokens);
        }
        SparseFeatureMode::CharNgram3To5 => {
            push_char_wb_ngrams(&raw_or_masked, 3, 5, &mut tokens);
        }
        SparseFeatureMode::WordAndChar => {
            push_word_unigrams_bigrams(&raw_or_masked, "", &mut tokens);
            push_char_wb_ngrams(&raw_or_masked, 3, 5, &mut tokens);
        }
        SparseFeatureMode::WordCharMaskedNumeric => {
            push_word_unigrams_bigrams(&raw_or_masked, "", &mut tokens);
            push_char_wb_ngrams(&raw_or_masked, 3, 5, &mut tokens);
            if config.dual_raw_and_masked {
                let masked = mask_entities(text);
                push_word_unigrams_bigrams(&masked, "m_", &mut tokens);
            }
        }
    }

    if config.include_numeric_stats {
        let lower = text.to_lowercase();
        let word_count = tokenize_words_simple(text).len();
        tokens.push(format!("stat:len_b{}", (word_count / 5).min(6)));
        if text.chars().any(|c| c.is_ascii_digit()) {
            tokens.push("stat:has_digit".to_string());
        }
        if text.contains('?') {
            tokens.push("stat:has_qmark".to_string());
        }
        if text.contains('$') || text.contains("€") || text.contains("£") || lower.contains("r$")
        {
            tokens.push("stat:has_currency".to_string());
        }
        if ["not", "never", "no ", "n't", "não", "nao", "nunca", "sem "]
            .iter()
            .any(|neg| lower.contains(neg))
        {
            tokens.push("stat:has_neg".to_string());
        }
    }
    tokens
}

/// Prediction returned by V5 classifiers, preserving sorted class probabilities,
/// raw margin, novelty, and abstention status.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClassifierPrediction {
    pub label: String,
    pub confidence: f64,
    pub margin: f64,
    pub novelty: f64,
    pub abstained: bool,
    pub probabilities: BTreeMap<String, f64>,
}

/// B0: Majority-class baseline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MajorityClassifier {
    pub majority_label: String,
    pub classes: Vec<String>,
    pub priors: BTreeMap<String, f64>,
}

impl MajorityClassifier {
    pub fn fit(labels: &[&str], taxonomy: &[String]) -> Self {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for c in taxonomy {
            counts.entry(c.clone()).or_insert(0);
        }
        for &l in labels {
            *counts.entry(l.to_string()).or_default() += 1;
        }
        let total = labels.len().max(1) as f64;
        let mut best_label = taxonomy.first().cloned().unwrap_or_default();
        let mut best_count = 0usize;
        let mut first = true;
        for (k, &cnt) in &counts {
            if first || cnt > best_count || (cnt == best_count && k < &best_label) {
                best_count = cnt;
                best_label = k.clone();
                first = false;
            }
        }
        let uniform = 1.0 / counts.len().max(1) as f64;
        let priors = counts
            .iter()
            .map(|(k, &cnt)| {
                let p = if labels.is_empty() {
                    uniform
                } else {
                    cnt as f64 / total
                };
                (k.clone(), p)
            })
            .collect();
        let classes = counts.keys().cloned().collect();
        Self {
            majority_label: best_label,
            classes,
            priors,
        }
    }

    pub fn predict(&self) -> ClassifierPrediction {
        let conf = self
            .priors
            .get(&self.majority_label)
            .copied()
            .unwrap_or(0.0);
        ClassifierPrediction {
            label: self.majority_label.clone(),
            confidence: conf,
            margin: 0.0,
            novelty: 1.0 - conf,
            abstained: false,
            probabilities: self.priors.clone(),
        }
    }
}

/// Hyperparameters for L2-regularized multinomial logistic regression.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinearTrainConfig {
    pub c_reg: f64,
    pub epochs: usize,
    pub learning_rate: f64,
    pub batch_size: usize,
    pub seed: u64,
}

impl Default for LinearTrainConfig {
    fn default() -> Self {
        Self {
            c_reg: 4.0,
            epochs: 40,
            learning_rate: 0.08,
            batch_size: 64,
            seed: 42,
        }
    }
}

/// Target probability matrix and distillation loss weights for [`SparseLinearClassifier::fit_distilled`].
#[derive(Debug, Clone, Copy)]
pub struct SparseDistillSpec<'a> {
    pub teacher_probs: &'a [Vec<f64>],
    pub hard_labels: Option<&'a [&'a str]>,
    pub alpha_soft: f64,
    pub temperature: f64,
}

/// Column-major sparse multinomial logistic regression classifier.
///
/// Weights are stored as `weights[feat_idx * num_classes + class_idx]` so
/// sparse inference only touches active features in the input text.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SparseLinearClassifier {
    pub vectorizer: SparseVectorizer,
    pub classes: Vec<String>,
    pub weights: Vec<f32>,
    pub bias: Vec<f32>,
}

impl SparseLinearClassifier {
    pub fn fit(
        texts: &[&str],
        labels: &[&str],
        feat_config: SparseFeatureConfig,
        train_config: &LinearTrainConfig,
    ) -> Self {
        let vectorizer = SparseVectorizer::fit(texts, feat_config);
        let sparse_x: Vec<Vec<(usize, f32)>> =
            texts.iter().map(|t| vectorizer.transform(t)).collect();
        let mut class_set = BTreeSet::new();
        for &l in labels {
            class_set.insert(l.to_string());
        }
        let classes: Vec<String> = class_set.into_iter().collect();
        let class_idx: HashMap<&str, usize> = classes
            .iter()
            .enumerate()
            .map(|(i, c)| (c.as_str(), i))
            .collect();
        let y: Vec<usize> = labels.iter().map(|l| class_idx[*l]).collect();

        let (weights, bias) = train_sparse_multinomial(
            &sparse_x,
            &y,
            None,
            vectorizer.num_features(),
            classes.len(),
            train_config,
            1.0,
            1.0,
        );
        Self {
            vectorizer,
            classes,
            weights,
            bias,
        }
    }

    /// Distill from teacher probability distributions (plus optional hard labels).
    pub fn fit_distilled(
        texts: &[&str],
        classes: Vec<String>,
        spec: SparseDistillSpec<'_>,
        feat_config: SparseFeatureConfig,
        train_config: &LinearTrainConfig,
    ) -> Self {
        let vectorizer = SparseVectorizer::fit(texts, feat_config);
        let sparse_x: Vec<Vec<(usize, f32)>> =
            texts.iter().map(|t| vectorizer.transform(t)).collect();
        let class_idx: HashMap<&str, usize> = classes
            .iter()
            .enumerate()
            .map(|(i, c)| (c.as_str(), i))
            .collect();
        let y: Vec<usize> = if let Some(hl) = spec.hard_labels {
            hl.iter()
                .map(|l| class_idx.get(*l).copied().unwrap_or(0))
                .collect()
        } else {
            spec.teacher_probs.iter().map(|p| argmax_f64(p)).collect()
        };
        let (weights, bias) = train_sparse_multinomial(
            &sparse_x,
            &y,
            Some(spec.teacher_probs),
            vectorizer.num_features(),
            classes.len(),
            train_config,
            spec.alpha_soft,
            spec.temperature,
        );
        Self {
            vectorizer,
            classes,
            weights,
            bias,
        }
    }

    pub fn logits_for_sparse(&self, x: &[(usize, f32)]) -> Vec<f64> {
        let k = self.classes.len();
        let mut logits: Vec<f64> = self.bias.iter().map(|&b| b as f64).collect();
        for &(col, val) in x {
            let offset = col * k;
            let vf = val as f64;
            for (slot, &w) in logits.iter_mut().zip(&self.weights[offset..offset + k]) {
                *slot += (w as f64) * vf;
            }
        }
        logits
    }

    pub fn predict_with_threshold(&self, text: &str, min_prob: f64) -> ClassifierPrediction {
        self.predict_with_logits(text, min_prob).0
    }

    /// Predict and also return raw logits `[f64; num_classes]`, normalized sparse query vector,
    /// in-vocab token support fraction, and extracted token count.
    pub fn predict_with_logits(
        &self,
        text: &str,
        min_prob: f64,
    ) -> (
        ClassifierPrediction,
        Vec<f64>,
        Vec<(usize, f32)>,
        f64,
        usize,
    ) {
        if self.classes.is_empty() {
            return (empty_prediction(), Vec::new(), Vec::new(), 0.0, 0);
        }
        let (x, support_frac, tok_count) = self.vectorizer.transform_with_support(text);
        let logits = self.logits_for_sparse(&x);
        let pred = prediction_from_logits(
            &self.classes,
            &logits,
            min_prob,
            if x.is_empty() { 1.0 } else { 0.0 },
        );
        (pred, logits, x, support_frac, tok_count)
    }

    pub fn predict(&self, text: &str) -> ClassifierPrediction {
        self.predict_with_threshold(text, 0.0)
    }

    pub fn weight_bytes(&self) -> usize {
        (self.weights.len() + self.bias.len()) * std::mem::size_of::<f32>()
    }

    /// Fit continually onto an expanding label set with warm-started weights, diagonal Fisher EWC
    /// retention against the previous model, LwF soft targets on previously seen classes, and
    /// inverse-frequency balanced class weighting so replay-constrained old intents do not collapse.
    pub fn fit_continual_ewc(
        texts: &[&str],
        labels: &[&str],
        feat_config: SparseFeatureConfig,
        train_config: &LinearTrainConfig,
        continual: &ContinualTrainSpec<'_>,
    ) -> Self {
        let vectorizer = SparseVectorizer::fit(texts, feat_config);
        let sparse_x: Vec<Vec<(usize, f32)>> =
            texts.iter().map(|t| vectorizer.transform(t)).collect();
        let mut class_set = BTreeSet::new();
        if let Some(prev) = continual.prev_model {
            for c in &prev.classes {
                class_set.insert(c.clone());
            }
        }
        for &l in labels {
            class_set.insert(l.to_string());
        }
        let classes: Vec<String> = class_set.into_iter().collect();
        let class_idx: HashMap<&str, usize> = classes
            .iter()
            .enumerate()
            .map(|(i, c)| (c.as_str(), i))
            .collect();
        let y: Vec<usize> = labels.iter().map(|l| class_idx[*l]).collect();
        let num_features = vectorizer.num_features();
        let num_classes = classes.len();

        let mut init_weights = vec![0.0f32; num_features * num_classes];
        let mut init_bias = vec![0.0f32; num_classes];
        let mut fisher = vec![0.0f32; num_features * num_classes];
        let mut soft_old_targets: Option<Vec<Vec<f64>>> = None;
        let mut old_class_indices: Vec<usize> = Vec::new();

        if let Some(prev) = continual.prev_model {
            let prev_k = prev.classes.len().max(1);
            let old_cls_to_new: Vec<Option<usize>> = prev
                .classes
                .iter()
                .map(|c| class_idx.get(c.as_str()).copied())
                .collect();
            for nc in old_cls_to_new.iter().flatten().copied() {
                old_class_indices.push(nc);
            }
            old_class_indices.sort_unstable();
            for (oc, nc_opt) in old_cls_to_new.iter().enumerate() {
                if let Some(nc) = nc_opt {
                    init_bias[*nc] = prev.bias[oc];
                }
            }
            for (tok, &new_col) in &vectorizer.vocab {
                if let Some(&old_col) = prev.vectorizer.vocab.get(tok) {
                    let old_off = old_col * prev_k;
                    let new_off = new_col * num_classes;
                    for (oc, nc_opt) in old_cls_to_new.iter().enumerate() {
                        if let Some(nc) = nc_opt {
                            init_weights[new_off + *nc] = prev.weights[old_off + oc];
                        }
                    }
                }
            }

            // Compute exact diagonal empirical Fisher information on old-class samples.
            let old_set: HashMap<&str, usize> = prev
                .classes
                .iter()
                .enumerate()
                .map(|(i, c)| (c.as_str(), i))
                .collect();
            let mut old_count = 0usize;
            for (i, &text) in texts.iter().enumerate() {
                if !old_set.contains_key(labels[i]) {
                    continue;
                }
                old_count += 1;
                let (px, _, _) = prev.vectorizer.transform_with_support(text);
                let prev_logits = prev.logits_for_sparse(&px);
                let prev_probs = softmax_f64(&prev_logits);
                for &(new_col, new_val) in &sparse_x[i] {
                    let v2 = new_val * new_val;
                    let off = new_col * num_classes;
                    for (oc, nc_opt) in old_cls_to_new.iter().enumerate() {
                        if let Some(nc) = nc_opt {
                            let p_oc = prev_probs[oc];
                            if p_oc >= 0.002 {
                                fisher[off + *nc] += (p_oc * (1.0 - p_oc)) as f32 * v2;
                            }
                        }
                    }
                }
            }
            if old_count > 0 {
                let scale = 1.0 / old_count as f32;
                for f in &mut fisher {
                    *f = (*f * scale).clamp(0.0, 4.0);
                }
            }

            if continual.soft_alpha > 0.0 {
                let temp = continual.temperature.max(1.0);
                let mut rows = Vec::with_capacity(texts.len());
                for &text in texts {
                    let (px, _, _) = prev.vectorizer.transform_with_support(text);
                    let scaled: Vec<f64> = prev
                        .logits_for_sparse(&px)
                        .into_iter()
                        .map(|z| z / temp)
                        .collect();
                    let probs = softmax_f64(&scaled);
                    let mut row = vec![0.0f64; num_classes];
                    for (oc, nc_opt) in old_cls_to_new.iter().enumerate() {
                        if let Some(nc) = nc_opt {
                            row[*nc] = probs[oc];
                        }
                    }
                    rows.push(row);
                }
                soft_old_targets = Some(rows);
            }
        }

        // Balance sample weights smoothly by inverse class frequency so small replay classes match new tasks.
        let mut cls_counts = vec![0usize; num_classes];
        for &yc in &y {
            cls_counts[yc] += 1;
        }
        let non_empty_c = cls_counts.iter().filter(|&&c| c > 0).count().max(1);
        let mean_cnt = texts.len().max(1) as f64 / non_empty_c as f64;
        let balanced_w: Vec<f64> = (0..texts.len())
            .map(|i| {
                let c_w = (mean_cnt / cls_counts[y[i]].max(1) as f64)
                    .sqrt()
                    .clamp(0.75, 2.2);
                let base = continual
                    .sample_weights
                    .and_then(|s| s.get(i).copied())
                    .unwrap_or(1.0);
                c_w * base
            })
            .collect();

        let (weights, bias) = train_sparse_continual(
            &sparse_x,
            &y,
            &balanced_w,
            soft_old_targets.as_deref(),
            &old_class_indices,
            init_weights,
            init_bias,
            &fisher,
            num_features,
            num_classes,
            train_config,
            continual,
        );
        Self {
            vectorizer,
            classes,
            weights,
            bias,
        }
    }
}

/// Configuration for EWC + LwF continual sparse updates.
pub struct ContinualTrainSpec<'a> {
    pub prev_model: Option<&'a SparseLinearClassifier>,
    pub ewc_lambda: f64,
    pub soft_alpha: f64,
    pub temperature: f64,
    pub sample_weights: Option<&'a [f64]>,
}

impl Default for ContinualTrainSpec<'_> {
    fn default() -> Self {
        Self {
            prev_model: None,
            ewc_lambda: 0.35,
            soft_alpha: 0.20,
            temperature: 2.0,
            sample_weights: None,
        }
    }
}

/// Dense L2-regularized multinomial logistic regression (for E5 or hybrid features).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DenseLinearClassifier {
    pub input_dim: usize,
    pub classes: Vec<String>,
    /// Row-major: `classes.len()` rows, each of length `input_dim`.
    pub weights: Vec<Vec<f32>>,
    pub bias: Vec<f32>,
}

impl DenseLinearClassifier {
    pub fn fit(embeddings: &[Vec<f32>], labels: &[&str], train_config: &LinearTrainConfig) -> Self {
        let input_dim = embeddings.first().map(|v| v.len()).unwrap_or(0);
        let mut class_set = BTreeSet::new();
        for &l in labels {
            class_set.insert(l.to_string());
        }
        let classes: Vec<String> = class_set.into_iter().collect();
        let class_idx: HashMap<&str, usize> = classes
            .iter()
            .enumerate()
            .map(|(i, c)| (c.as_str(), i))
            .collect();
        let y: Vec<usize> = labels.iter().map(|l| class_idx[*l]).collect();

        let (weights, bias) = train_dense_multinomial(
            embeddings,
            &y,
            None,
            input_dim,
            classes.len(),
            train_config,
            1.0,
        );
        Self {
            input_dim,
            classes,
            weights,
            bias,
        }
    }

    pub fn fit_distilled(
        embeddings: &[Vec<f32>],
        classes: Vec<String>,
        teacher_probs: &[Vec<f64>],
        hard_labels: Option<&[&str]>,
        alpha_soft: f64,
        train_config: &LinearTrainConfig,
    ) -> Self {
        let input_dim = embeddings.first().map(|v| v.len()).unwrap_or(0);
        let class_idx: HashMap<&str, usize> = classes
            .iter()
            .enumerate()
            .map(|(i, c)| (c.as_str(), i))
            .collect();
        let y: Vec<usize> = if let Some(hl) = hard_labels {
            hl.iter()
                .map(|l| class_idx.get(*l).copied().unwrap_or(0))
                .collect()
        } else {
            teacher_probs.iter().map(|p| argmax_f64(p)).collect()
        };
        let (weights, bias) = train_dense_multinomial(
            embeddings,
            &y,
            Some(teacher_probs),
            input_dim,
            classes.len(),
            train_config,
            alpha_soft,
        );
        Self {
            input_dim,
            classes,
            weights,
            bias,
        }
    }

    pub fn logits(&self, embedding: &[f32]) -> Vec<f64> {
        let mut out = Vec::with_capacity(self.classes.len());
        for (c, w) in self.weights.iter().enumerate() {
            let dot = SimdFeatureVectorizer::dot_product(w, embedding) as f64;
            out.push(dot + self.bias[c] as f64);
        }
        out
    }

    pub fn predict_with_threshold(&self, embedding: &[f32], min_prob: f64) -> ClassifierPrediction {
        if self.classes.is_empty() {
            return empty_prediction();
        }
        let logits = self.logits(embedding);
        prediction_from_logits(&self.classes, &logits, min_prob, 0.0)
    }

    pub fn predict(&self, embedding: &[f32]) -> ClassifierPrediction {
        self.predict_with_threshold(embedding, 0.0)
    }

    pub fn weight_bytes(&self) -> usize {
        (self.classes.len() * self.input_dim + self.bias.len()) * std::mem::size_of::<f32>()
    }
}

/// Compact 1-hidden-layer MLP over frozen embeddings (Experiment C).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DenseMlpClassifier {
    pub input_dim: usize,
    pub hidden_dim: usize,
    pub classes: Vec<String>,
    pub w1: Vec<f32>,
    pub b1: Vec<f32>,
    pub w2: Vec<f32>,
    pub b2: Vec<f32>,
}

impl DenseMlpClassifier {
    pub fn fit(
        embeddings: &[Vec<f32>],
        labels: &[&str],
        hidden_dim: usize,
        l2_lambda: f64,
        epochs: usize,
        lr: f64,
        seed: u64,
    ) -> Self {
        let input_dim = embeddings.first().map(|v| v.len()).unwrap_or(0);
        let mut class_set = BTreeSet::new();
        for &l in labels {
            class_set.insert(l.to_string());
        }
        let classes: Vec<String> = class_set.into_iter().collect();
        let num_classes = classes.len();
        if embeddings.is_empty() || input_dim == 0 || num_classes == 0 {
            return Self {
                input_dim,
                hidden_dim,
                classes,
                w1: Vec::new(),
                b1: Vec::new(),
                w2: Vec::new(),
                b2: Vec::new(),
            };
        }
        let class_idx: HashMap<&str, usize> = classes
            .iter()
            .enumerate()
            .map(|(i, c)| (c.as_str(), i))
            .collect();
        let y: Vec<usize> = labels.iter().map(|l| class_idx[*l]).collect();

        let mut rng = SplitMix64::new(seed);
        let scale1 = (2.0 / input_dim.max(1) as f64).sqrt() as f32;
        let scale2 = (1.0 / hidden_dim.max(1) as f64).sqrt() as f32;
        let mut w1: Vec<f32> = (0..hidden_dim * input_dim)
            .map(|_| rng.next_signed_f32() * scale1)
            .collect();
        let mut b1 = vec![0.0f32; hidden_dim];
        let mut w2: Vec<f32> = (0..num_classes * hidden_dim)
            .map(|_| rng.next_signed_f32() * scale2)
            .collect();
        let mut b2 = vec![0.0f32; num_classes];

        let mut m_w1 = vec![0.0f32; w1.len()];
        let mut v_w1 = vec![0.0f32; w1.len()];
        let mut m_b1 = vec![0.0f32; b1.len()];
        let mut v_b1 = vec![0.0f32; b1.len()];
        let mut m_w2 = vec![0.0f32; w2.len()];
        let mut v_w2 = vec![0.0f32; w2.len()];
        let mut m_b2 = vec![0.0f32; b2.len()];
        let mut v_b2 = vec![0.0f32; b2.len()];

        let n = embeddings.len();
        let batch_size = 64usize.min(n).max(1);
        let mut order: Vec<usize> = (0..n).collect();
        let mut step = 0usize;

        for epoch in 0..epochs {
            rng.shuffle(&mut order);
            let cur_lr = lr
                * 0.5
                * (1.0 + (std::f64::consts::PI * epoch as f64 / epochs.max(1) as f64).cos());
            let cur_lr = cur_lr.max(lr * 0.05) as f32;

            for chunk in order.chunks(batch_size) {
                step += 1;
                let bs = chunk.len() as f32;
                let mut g_w1 = vec![0.0f32; w1.len()];
                let mut g_b1 = vec![0.0f32; b1.len()];
                let mut g_w2 = vec![0.0f32; w2.len()];
                let mut g_b2 = vec![0.0f32; b2.len()];

                for &idx in chunk {
                    let x = &embeddings[idx];
                    let target = y[idx];
                    let mut h = vec![0.0f32; hidden_dim];
                    for j in 0..hidden_dim {
                        let row = &w1[j * input_dim..(j + 1) * input_dim];
                        let pre = SimdFeatureVectorizer::dot_product(row, x) + b1[j];
                        h[j] = pre.max(0.0);
                    }
                    let mut logits = vec![0.0f64; num_classes];
                    for c in 0..num_classes {
                        let row = &w2[c * hidden_dim..(c + 1) * hidden_dim];
                        logits[c] =
                            SimdFeatureVectorizer::dot_product(row, &h) as f64 + b2[c] as f64;
                    }
                    let probs = softmax_f64(&logits);
                    let mut d_h = vec![0.0f32; hidden_dim];
                    for c in 0..num_classes {
                        let diff = (probs[c] - if c == target { 1.0 } else { 0.0 }) as f32 / bs;
                        g_b2[c] += diff;
                        let w2_row = &w2[c * hidden_dim..(c + 1) * hidden_dim];
                        let gw2_row = &mut g_w2[c * hidden_dim..(c + 1) * hidden_dim];
                        for j in 0..hidden_dim {
                            gw2_row[j] += diff * h[j];
                            d_h[j] += diff * w2_row[j];
                        }
                    }
                    for j in 0..hidden_dim {
                        if h[j] <= 0.0 {
                            continue;
                        }
                        let dj = d_h[j];
                        g_b1[j] += dj;
                        let gw1_row = &mut g_w1[j * input_dim..(j + 1) * input_dim];
                        for (g, &xv) in gw1_row.iter_mut().zip(x.iter()) {
                            *g += dj * xv;
                        }
                    }
                }

                let decay = l2_lambda as f32;
                for i in 0..w1.len() {
                    g_w1[i] += decay * w1[i];
                }
                for i in 0..w2.len() {
                    g_w2[i] += decay * w2[i];
                }

                adam_update(&mut w1, &g_w1, &mut m_w1, &mut v_w1, cur_lr, step);
                adam_update(&mut b1, &g_b1, &mut m_b1, &mut v_b1, cur_lr, step);
                adam_update(&mut w2, &g_w2, &mut m_w2, &mut v_w2, cur_lr, step);
                adam_update(&mut b2, &g_b2, &mut m_b2, &mut v_b2, cur_lr, step);
            }
        }

        Self {
            input_dim,
            hidden_dim,
            classes,
            w1,
            b1,
            w2,
            b2,
        }
    }

    pub fn predict(&self, embedding: &[f32]) -> ClassifierPrediction {
        if self.classes.is_empty() || self.hidden_dim == 0 {
            return empty_prediction();
        }
        let mut h = vec![0.0f32; self.hidden_dim];
        for (j, slot) in h.iter_mut().enumerate() {
            let row = &self.w1[j * self.input_dim..(j + 1) * self.input_dim];
            *slot = (SimdFeatureVectorizer::dot_product(row, embedding) + self.b1[j]).max(0.0);
        }
        let mut logits = Vec::with_capacity(self.classes.len());
        for c in 0..self.classes.len() {
            let row = &self.w2[c * self.hidden_dim..(c + 1) * self.hidden_dim];
            logits.push(SimdFeatureVectorizer::dot_product(row, &h) as f64 + self.b2[c] as f64);
        }
        prediction_from_logits(&self.classes, &logits, 0.0, 0.0)
    }
}

/// Experiment A: Nearest-example classifier (k-NN over L2-normalized embeddings).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NearestExampleClassifier {
    pub k: usize,
    pub temperature: f64,
    pub min_similarity: f64,
    pub min_margin: f64,
    pub classes: Vec<String>,
    pub items: Vec<(Vec<f32>, usize)>,
}

impl NearestExampleClassifier {
    pub fn fit(
        embeddings: &[Vec<f32>],
        labels: &[&str],
        k: usize,
        temperature: f64,
        min_similarity: f64,
        min_margin: f64,
    ) -> Self {
        let mut class_set = BTreeSet::new();
        for &l in labels {
            class_set.insert(l.to_string());
        }
        let classes: Vec<String> = class_set.into_iter().collect();
        let class_idx: HashMap<&str, usize> = classes
            .iter()
            .enumerate()
            .map(|(i, c)| (c.as_str(), i))
            .collect();
        let items = embeddings
            .iter()
            .zip(labels.iter())
            .map(|(v, l)| {
                let mut nv = v.clone();
                SimdFeatureVectorizer::normalize_l2(&mut nv);
                (nv, class_idx[*l])
            })
            .collect();
        Self {
            k: k.max(1),
            temperature: temperature.max(1e-3),
            min_similarity,
            min_margin,
            classes,
            items,
        }
    }

    pub fn predict(&self, query: &[f32]) -> ClassifierPrediction {
        if self.classes.is_empty() || self.items.is_empty() {
            return empty_prediction();
        }
        let mut q = query.to_vec();
        SimdFeatureVectorizer::normalize_l2(&mut q);

        let mut sims: Vec<(f32, usize)> = self
            .items
            .iter()
            .map(|(vec, cls)| (SimdFeatureVectorizer::dot_product(&q, vec), *cls))
            .collect();
        sims.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(&b.1))
        });

        let top_sim = sims[0].0 as f64;
        let top_k = &sims[..self.k.min(sims.len())];
        let mut evidence = vec![0.0f64; self.classes.len()];
        let max_s = top_k[0].0 as f64;
        for &(sim, cls) in top_k {
            evidence[cls] += ((sim as f64 - max_s) / self.temperature).exp();
        }
        let total: f64 = evidence.iter().sum::<f64>().max(1e-12);
        let probs: Vec<f64> = evidence.iter().map(|v| v / total).collect();

        let mut ranked: Vec<(usize, f64)> = probs.iter().copied().enumerate().collect();
        ranked.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| self.classes[a.0].cmp(&self.classes[b.0]))
        });
        let best_idx = ranked[0].0;
        let best_p = ranked[0].1;
        let second_p = ranked.get(1).map(|x| x.1).unwrap_or(0.0);
        let margin = (best_p - second_p).max(0.0);
        let novelty = (1.0 - top_sim).clamp(0.0, 1.0);
        let abstained = top_sim < self.min_similarity || margin < self.min_margin;

        let mut prob_map = BTreeMap::new();
        for (i, c) in self.classes.iter().enumerate() {
            prob_map.insert(c.clone(), probs[i]);
        }

        ClassifierPrediction {
            label: if abstained {
                String::new()
            } else {
                self.classes[best_idx].clone()
            },
            confidence: best_p,
            margin,
            novelty,
            abstained,
            probabilities: prob_map,
        }
    }
}

/// Experiment B: Multi-prototype dense classifier with spherical k-means++ and
/// negative-margin boundary scoring.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiPrototypeClassifier {
    pub classes: Vec<String>,
    /// Prototypes per class: `(class_index, unit_centroid_vector, weight)`.
    pub prototypes: Vec<(usize, Vec<f32>, f32)>,
    pub negative_weight: f64,
    pub temperature: f64,
    pub min_similarity: f64,
}

impl MultiPrototypeClassifier {
    pub fn fit(
        embeddings: &[Vec<f32>],
        labels: &[&str],
        prototypes_per_class: usize,
        merge_cosine_threshold: f32,
        negative_weight: f64,
        temperature: f64,
        min_similarity: f64,
    ) -> Self {
        let mut by_class: BTreeMap<String, Vec<Vec<f32>>> = BTreeMap::new();
        for (vec, &label) in embeddings.iter().zip(labels.iter()) {
            let mut v = vec.clone();
            SimdFeatureVectorizer::normalize_l2(&mut v);
            by_class.entry(label.to_string()).or_default().push(v);
        }
        let classes: Vec<String> = by_class.keys().cloned().collect();
        let mut prototypes = Vec::new();
        for (c_idx, label) in classes.iter().enumerate() {
            let vecs = &by_class[label];
            let centers = spherical_kmeans_pp(vecs, prototypes_per_class.max(1));
            let consolidated = consolidate_prototypes(centers, merge_cosine_threshold);
            for (center, support) in consolidated {
                prototypes.push((c_idx, center, support as f32));
            }
        }
        Self {
            classes,
            prototypes,
            negative_weight,
            temperature: temperature.max(1e-3),
            min_similarity,
        }
    }

    pub fn num_prototypes(&self) -> usize {
        self.prototypes.len()
    }

    pub fn predict(&self, query: &[f32]) -> ClassifierPrediction {
        if self.classes.is_empty() || self.prototypes.is_empty() {
            return empty_prediction();
        }
        let mut q = query.to_vec();
        SimdFeatureVectorizer::normalize_l2(&mut q);

        let mut class_max = vec![f64::NEG_INFINITY; self.classes.len()];
        for (c_idx, proto, _) in &self.prototypes {
            let sim = SimdFeatureVectorizer::dot_product(&q, proto) as f64;
            if sim > class_max[*c_idx] {
                class_max[*c_idx] = sim;
            }
        }
        let raw_top_sim = class_max
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max)
            .clamp(-1.0, 1.0);

        let mut logits = vec![0.0f64; self.classes.len()];
        for c in 0..self.classes.len() {
            let neg = class_max
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != c)
                .map(|(_, &s)| s)
                .fold(f64::NEG_INFINITY, f64::max);
            let neg_term = if neg.is_finite() { neg } else { 0.0 };
            logits[c] = (class_max[c] - self.negative_weight * neg_term) / self.temperature;
        }
        let mut pred = prediction_from_logits(
            &self.classes,
            &logits,
            0.0,
            (1.0 - raw_top_sim).clamp(0.0, 1.0),
        );
        if raw_top_sim < self.min_similarity {
            pred.abstained = true;
            pred.label.clear();
        }
        pred
    }
}

/// Active learning query strategies (§17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActiveQueryStrategy {
    Random,
    Uncertainty,
    Margin,
    Diversity,
    RepresentativeCluster,
    HybridUncertaintyDiversity,
}

impl ActiveQueryStrategy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Random => "random",
            Self::Uncertainty => "uncertainty",
            Self::Margin => "margin",
            Self::Diversity => "diversity",
            Self::RepresentativeCluster => "representative_cluster",
            Self::HybridUncertaintyDiversity => "hybrid_uncertainty_diversity",
        }
    }
}

/// Select `batch_k` pool indices to query an annotation oracle.
pub fn select_active_batch(
    strategy: ActiveQueryStrategy,
    pool_indices: &[usize],
    pool_probs: &[Vec<f64>],
    pool_vectors: &[Vec<f32>],
    labeled_vectors: &[Vec<f32>],
    batch_k: usize,
    seed: u64,
) -> Vec<usize> {
    if pool_indices.is_empty() || batch_k == 0 {
        return Vec::new();
    }
    let k = batch_k.min(pool_indices.len());
    match strategy {
        ActiveQueryStrategy::Random => {
            let mut ranked: Vec<(u64, usize)> = pool_indices
                .iter()
                .map(|&idx| (hash_u64(seed, idx as u64), idx))
                .collect();
            ranked.sort_by_key(|x| x.0);
            ranked.into_iter().take(k).map(|x| x.1).collect()
        }
        ActiveQueryStrategy::Uncertainty => {
            let mut scored: Vec<(f64, usize)> = pool_indices
                .iter()
                .zip(pool_probs.iter())
                .map(|(&idx, probs)| (entropy_f64(probs), idx))
                .collect();
            scored.sort_by(|a, b| {
                b.0.partial_cmp(&a.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.1.cmp(&b.1))
            });
            scored.into_iter().take(k).map(|x| x.1).collect()
        }
        ActiveQueryStrategy::Margin => {
            let mut scored: Vec<(f64, usize)> = pool_indices
                .iter()
                .zip(pool_probs.iter())
                .map(|(&idx, probs)| {
                    let mut p = probs.clone();
                    p.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
                    let margin =
                        p.first().copied().unwrap_or(0.0) - p.get(1).copied().unwrap_or(0.0);
                    (margin, idx)
                })
                .collect();
            // Smallest margin = highest ambiguity.
            scored.sort_by(|a, b| {
                a.0.partial_cmp(&b.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.1.cmp(&b.1))
            });
            scored.into_iter().take(k).map(|x| x.1).collect()
        }
        ActiveQueryStrategy::Diversity | ActiveQueryStrategy::HybridUncertaintyDiversity => {
            let mut selected_pos: Vec<usize> = Vec::with_capacity(k);
            let mut chosen_vecs: Vec<Vec<f32>> = labeled_vectors.to_vec();
            let mut min_dist: Vec<f64> = pool_vectors
                .iter()
                .map(|v| nearest_cosine_distance(v, &chosen_vecs))
                .collect();
            let uncertainties: Vec<f64> = pool_probs.iter().map(|p| entropy_f64(p)).collect();
            let max_u = uncertainties.iter().copied().fold(1e-9, f64::max);
            let mut used = vec![false; pool_indices.len()];

            for _ in 0..k {
                let mut best_pos = 0usize;
                let mut best_score = f64::NEG_INFINITY;
                for pos in 0..pool_indices.len() {
                    if used[pos] {
                        continue;
                    }
                    let div = min_dist[pos];
                    let score = if strategy == ActiveQueryStrategy::HybridUncertaintyDiversity {
                        0.55 * (uncertainties[pos] / max_u) + 0.45 * div
                    } else {
                        div
                    };
                    if score > best_score {
                        best_score = score;
                        best_pos = pos;
                    }
                }
                used[best_pos] = true;
                selected_pos.push(pool_indices[best_pos]);
                let added = &pool_vectors[best_pos];
                for pos in 0..pool_indices.len() {
                    if !used[pos] {
                        let d = (1.0
                            - SimdFeatureVectorizer::dot_product(&pool_vectors[pos], added) as f64)
                            .clamp(0.0, 2.0);
                        if d < min_dist[pos] {
                            min_dist[pos] = d;
                        }
                    }
                }
                chosen_vecs.push(added.clone());
            }
            selected_pos
        }
        ActiveQueryStrategy::RepresentativeCluster => {
            // Greedy medoid/coverage selection: maximize total similarity of pool items to nearest selected rep.
            let mut selected_pos: Vec<usize> = Vec::with_capacity(k);
            let mut best_cov = vec![0.0f64; pool_vectors.len()];
            let mut used = vec![false; pool_indices.len()];
            // Subsample candidate medoids deterministically if pool is large so O(M*N) stays bounded.
            let step = (pool_vectors.len() / 200).max(1);
            for _ in 0..k {
                let mut best_pos = 0usize;
                let mut best_gain = f64::NEG_INFINITY;
                for pos in (0..pool_vectors.len()).step_by(step) {
                    if used[pos] {
                        continue;
                    }
                    let cand = &pool_vectors[pos];
                    let gain: f64 = pool_vectors
                        .iter()
                        .enumerate()
                        .step_by(step)
                        .map(|(j, v)| {
                            let sim = SimdFeatureVectorizer::dot_product(cand, v).max(0.0) as f64;
                            (sim - best_cov[j]).max(0.0)
                        })
                        .sum();
                    if gain > best_gain {
                        best_gain = gain;
                        best_pos = pos;
                    }
                }
                used[best_pos] = true;
                selected_pos.push(pool_indices[best_pos]);
                let chosen = &pool_vectors[best_pos];
                for (j, v) in pool_vectors.iter().enumerate() {
                    let sim = SimdFeatureVectorizer::dot_product(chosen, v).max(0.0) as f64;
                    if sim > best_cov[j] {
                        best_cov[j] = sim;
                    }
                }
            }
            selected_pos
        }
    }
}

fn nearest_cosine_distance(v: &[f32], reference: &[Vec<f32>]) -> f64 {
    if reference.is_empty() {
        return 1.0;
    }
    let max_sim = reference
        .iter()
        .map(|r| SimdFeatureVectorizer::dot_product(v, r) as f64)
        .fold(-1.0f64, f64::max);
    (1.0 - max_sim).clamp(0.0, 2.0)
}

fn spherical_kmeans_pp(vecs: &[Vec<f32>], k: usize) -> Vec<(Vec<f32>, usize)> {
    if vecs.is_empty() {
        return Vec::new();
    }
    let k = k.min(vecs.len());
    let dim = vecs[0].len();
    // Deterministic first center: vector closest to mean centroid.
    let mut mean = vec![0.0f32; dim];
    for v in vecs {
        for (m, &x) in mean.iter_mut().zip(v.iter()) {
            *m += x;
        }
    }
    SimdFeatureVectorizer::normalize_l2(&mut mean);
    let mut first_idx = 0usize;
    let mut best_sim = f32::NEG_INFINITY;
    for (i, v) in vecs.iter().enumerate() {
        let s = SimdFeatureVectorizer::dot_product(v, &mean);
        if s > best_sim {
            best_sim = s;
            first_idx = i;
        }
    }
    let mut centers = vec![vecs[first_idx].clone()];

    // Deterministic farthest-point k-means++ initialization.
    while centers.len() < k {
        let mut best_idx = 0usize;
        let mut best_min_sim = f32::INFINITY;
        for (i, v) in vecs.iter().enumerate() {
            let max_s = centers
                .iter()
                .map(|c| SimdFeatureVectorizer::dot_product(v, c))
                .fold(f32::NEG_INFINITY, f32::max);
            if max_s < best_min_sim {
                best_min_sim = max_s;
                best_idx = i;
            }
        }
        centers.push(vecs[best_idx].clone());
    }

    let mut assign = vec![0usize; vecs.len()];
    for _ in 0..8 {
        let mut changed = false;
        for (i, v) in vecs.iter().enumerate() {
            let mut best_c = 0usize;
            let mut best_s = f32::NEG_INFINITY;
            for (c_idx, c) in centers.iter().enumerate() {
                let s = SimdFeatureVectorizer::dot_product(v, c);
                if s > best_s {
                    best_s = s;
                    best_c = c_idx;
                }
            }
            if assign[i] != best_c {
                assign[i] = best_c;
                changed = true;
            }
        }
        let mut sums = vec![vec![0.0f32; dim]; k];
        let mut counts = vec![0usize; k];
        for (i, v) in vecs.iter().enumerate() {
            let c = assign[i];
            counts[c] += 1;
            for (dst, &src) in sums[c].iter_mut().zip(v.iter()) {
                *dst += src;
            }
        }
        for c in 0..k {
            if counts[c] > 0 {
                SimdFeatureVectorizer::normalize_l2(&mut sums[c]);
                centers[c] = sums[c].clone();
            }
        }
        if !changed {
            break;
        }
    }
    let mut final_counts = vec![0usize; k];
    for &c in &assign {
        final_counts[c] += 1;
    }
    centers
        .into_iter()
        .zip(final_counts)
        .filter(|(_, cnt)| *cnt > 0)
        .collect()
}

fn consolidate_prototypes(
    clusters: Vec<(Vec<f32>, usize)>,
    merge_cosine_threshold: f32,
) -> Vec<(Vec<f32>, usize)> {
    if clusters.len() <= 1 || merge_cosine_threshold >= 1.0 {
        return clusters;
    }
    let mut kept: Vec<(Vec<f32>, usize)> = Vec::new();
    for (vec, support) in clusters {
        let mut merged = false;
        for (existing_vec, existing_sup) in &mut kept {
            let sim = SimdFeatureVectorizer::dot_product(existing_vec, &vec);
            if sim >= merge_cosine_threshold {
                let w1 = *existing_sup as f32;
                let w2 = support as f32;
                for (a, &b) in existing_vec.iter_mut().zip(vec.iter()) {
                    *a = (*a * w1 + b * w2) / (w1 + w2);
                }
                SimdFeatureVectorizer::normalize_l2(existing_vec);
                *existing_sup += support;
                merged = true;
                break;
            }
        }
        if !merged {
            kept.push((vec, support));
        }
    }
    kept
}

#[allow(clippy::too_many_arguments)]
fn train_sparse_multinomial(
    x_rows: &[Vec<(usize, f32)>],
    y: &[usize],
    soft_targets: Option<&[Vec<f64>]>,
    num_features: usize,
    num_classes: usize,
    cfg: &LinearTrainConfig,
    alpha_soft: f64,
    temperature: f64,
) -> (Vec<f32>, Vec<f32>) {
    let mut weights = vec![0.0f32; num_features * num_classes];
    let mut bias = vec![0.0f32; num_classes];
    if x_rows.is_empty() || num_features == 0 || num_classes == 0 {
        return (weights, bias);
    }

    let n = x_rows.len();
    let lambda = (1.0 / (cfg.c_reg.max(1e-4) * n as f64)) as f32;
    let batch_size = cfg.batch_size.min(n).max(1);

    // Column-sparse Adam: track only touched feature rows per mini-batch!
    let mut m_w = vec![0.0f32; weights.len()];
    let mut v_w = vec![0.0f32; weights.len()];
    let mut m_b = vec![0.0f32; num_classes];
    let mut v_b = vec![0.0f32; num_classes];
    let mut order: Vec<usize> = (0..n).collect();
    let mut rng = SplitMix64::new(cfg.seed);
    let mut step = 0usize;
    let mut grad_rows: HashMap<usize, Vec<f32>> = HashMap::new();

    for epoch in 0..cfg.epochs {
        rng.shuffle(&mut order);
        let lr = (cfg.learning_rate
            * 0.5
            * (1.0 + (std::f64::consts::PI * epoch as f64 / cfg.epochs.max(1) as f64).cos()))
        .max(cfg.learning_rate * 0.05) as f32;

        for chunk in order.chunks(batch_size) {
            step += 1;
            let bs = chunk.len() as f32;
            grad_rows.clear();
            let mut g_b = vec![0.0f32; num_classes];

            for &row_idx in chunk {
                let x = &x_rows[row_idx];
                let mut logits = vec![0.0f64; num_classes];
                for c in 0..num_classes {
                    logits[c] = bias[c] as f64;
                }
                for &(col, val) in x {
                    let off = col * num_classes;
                    let vf = val as f64;
                    for c in 0..num_classes {
                        logits[c] += (weights[off + c] as f64) * vf;
                    }
                }
                let probs = softmax_f64(&logits);
                let mut d_logit = vec![0.0f32; num_classes];
                if let Some(soft) = soft_targets {
                    let soft_row = &soft[row_idx];
                    let scaled_logits: Vec<f64> = logits.iter().map(|z| z / temperature).collect();
                    let probs_t = softmax_f64(&scaled_logits);
                    let hard_w = 1.0 - alpha_soft;
                    let target = y[row_idx];
                    for c in 0..num_classes {
                        let hard_g = probs[c] - if c == target { 1.0 } else { 0.0 };
                        let soft_g = (probs_t[c] - soft_row[c]) * temperature;
                        d_logit[c] = ((hard_w * hard_g + alpha_soft * soft_g) as f32) / bs;
                        g_b[c] += d_logit[c];
                    }
                } else {
                    let target = y[row_idx];
                    for c in 0..num_classes {
                        d_logit[c] = ((probs[c] - if c == target { 1.0 } else { 0.0 }) as f32) / bs;
                        g_b[c] += d_logit[c];
                    }
                }

                for &(col, val) in x {
                    let entry = grad_rows
                        .entry(col)
                        .or_insert_with(|| vec![0.0f32; num_classes]);
                    for c in 0..num_classes {
                        entry[c] += d_logit[c] * val;
                    }
                }
            }

            let beta1 = 0.9f32;
            let beta2 = 0.999f32;
            let b1_corr = 1.0 - beta1.powi(step as i32);
            let b2_corr = 1.0 - beta2.powi(step as i32);
            let eps = 1e-8f32;
            let lr_decay = lr * lambda;

            for c in 0..num_classes {
                m_b[c] = beta1 * m_b[c] + (1.0 - beta1) * g_b[c];
                v_b[c] = beta2 * v_b[c] + (1.0 - beta2) * g_b[c] * g_b[c];
                let m_hat = m_b[c] / b1_corr;
                let v_hat = v_b[c] / b2_corr;
                bias[c] -= lr * m_hat / (v_hat.sqrt() + eps);
            }
            for (col, g_vec) in &grad_rows {
                let off = col * num_classes;
                for (c, &g) in g_vec.iter().enumerate().take(num_classes) {
                    let idx = off + c;
                    m_w[idx] = beta1 * m_w[idx] + (1.0 - beta1) * g;
                    v_w[idx] = beta2 * v_w[idx] + (1.0 - beta2) * g * g;
                    let m_hat = m_w[idx] / b1_corr;
                    let v_hat = v_w[idx] / b2_corr;
                    weights[idx] =
                        weights[idx] * (1.0 - lr_decay) - lr * m_hat / (v_hat.sqrt() + eps);
                }
            }
        }
    }

    (weights, bias)
}

#[allow(clippy::too_many_arguments)]
fn train_sparse_continual(
    x_rows: &[Vec<(usize, f32)>],
    y: &[usize],
    sample_weights: &[f64],
    soft_old_targets: Option<&[Vec<f64>]>,
    old_class_indices: &[usize],
    mut weights: Vec<f32>,
    mut bias: Vec<f32>,
    fisher: &[f32],
    num_features: usize,
    num_classes: usize,
    cfg: &LinearTrainConfig,
    continual: &ContinualTrainSpec<'_>,
) -> (Vec<f32>, Vec<f32>) {
    if x_rows.is_empty() || num_features == 0 || num_classes == 0 {
        return (weights, bias);
    }
    let anchor_weights = weights.clone();
    let n = x_rows.len();
    let lambda = (1.0 / (cfg.c_reg.max(1e-4) * n as f64)) as f32;
    let ewc_lam = continual.ewc_lambda.max(0.0) as f32;
    let batch_size = cfg.batch_size.min(n).max(1);
    let has_old_distill = soft_old_targets.is_some() && !old_class_indices.is_empty();

    let mut m_w = vec![0.0f32; weights.len()];
    let mut v_w = vec![0.0f32; weights.len()];
    let mut m_b = vec![0.0f32; num_classes];
    let mut v_b = vec![0.0f32; num_classes];
    let mut order: Vec<usize> = (0..n).collect();
    let mut rng = SplitMix64::new(cfg.seed);
    let mut step = 0usize;
    let mut grad_rows: HashMap<usize, Vec<f32>> = HashMap::new();
    let temp = continual.temperature.max(1.0);
    let alpha_soft = continual.soft_alpha.clamp(0.0, 0.8);

    for epoch in 0..cfg.epochs {
        rng.shuffle(&mut order);
        let lr = (cfg.learning_rate
            * 0.5
            * (1.0 + (std::f64::consts::PI * epoch as f64 / cfg.epochs.max(1) as f64).cos()))
        .max(cfg.learning_rate * 0.05) as f32;

        for chunk in order.chunks(batch_size) {
            step += 1;
            let bs = chunk.len() as f32;
            grad_rows.clear();
            let mut g_b = vec![0.0f32; num_classes];

            for &row_idx in chunk {
                let x = &x_rows[row_idx];
                let sw = sample_weights.get(row_idx).copied().unwrap_or(1.0);
                let mut logits = vec![0.0f64; num_classes];
                for c in 0..num_classes {
                    logits[c] = bias[c] as f64;
                }
                for &(col, val) in x {
                    let off = col * num_classes;
                    let vf = val as f64;
                    for c in 0..num_classes {
                        logits[c] += (weights[off + c] as f64) * vf;
                    }
                }
                let probs = softmax_f64(&logits);
                let mut d_logit = vec![0.0f32; num_classes];
                let target = y[row_idx];
                if let (Some(soft), true) = (soft_old_targets, has_old_distill) {
                    let soft_row = &soft[row_idx];
                    let old_scaled: Vec<f64> = old_class_indices
                        .iter()
                        .map(|&oc| logits[oc] / temp)
                        .collect();
                    let probs_old_t = softmax_f64(&old_scaled);
                    let hard_w = 1.0 - alpha_soft;
                    for c in 0..num_classes {
                        let hard_g = probs[c] - if c == target { 1.0 } else { 0.0 };
                        d_logit[c] = ((sw * hard_w * hard_g) as f32) / bs;
                    }
                    for (pos, &oc) in old_class_indices.iter().enumerate() {
                        let soft_g = (probs_old_t[pos] - soft_row[oc]) * temp;
                        d_logit[oc] += ((sw * alpha_soft * soft_g) as f32) / bs;
                    }
                    for c in 0..num_classes {
                        g_b[c] += d_logit[c];
                    }
                } else {
                    for c in 0..num_classes {
                        d_logit[c] =
                            ((sw * (probs[c] - if c == target { 1.0 } else { 0.0 })) as f32) / bs;
                        g_b[c] += d_logit[c];
                    }
                }

                for &(col, val) in x {
                    let entry = grad_rows
                        .entry(col)
                        .or_insert_with(|| vec![0.0f32; num_classes]);
                    for c in 0..num_classes {
                        entry[c] += d_logit[c] * val;
                    }
                }
            }

            let beta1 = 0.9f32;
            let beta2 = 0.999f32;
            let b1_corr = 1.0 - beta1.powi(step as i32);
            let b2_corr = 1.0 - beta2.powi(step as i32);
            let eps = 1e-8f32;
            let lr_decay = lr * lambda;

            for c in 0..num_classes {
                m_b[c] = beta1 * m_b[c] + (1.0 - beta1) * g_b[c];
                v_b[c] = beta2 * v_b[c] + (1.0 - beta2) * g_b[c] * g_b[c];
                let m_hat = m_b[c] / b1_corr;
                let v_hat = v_b[c] / b2_corr;
                bias[c] -= lr * m_hat / (v_hat.sqrt() + eps);
            }
            for (col, g_vec) in &grad_rows {
                let off = col * num_classes;
                for (c, &g_raw) in g_vec.iter().enumerate().take(num_classes) {
                    let idx = off + c;
                    let ewc_g = if ewc_lam > 0.0 && fisher[idx] > 0.0 {
                        ewc_lam * fisher[idx] * (weights[idx] - anchor_weights[idx])
                    } else {
                        0.0
                    };
                    let g = g_raw + ewc_g;
                    m_w[idx] = beta1 * m_w[idx] + (1.0 - beta1) * g;
                    v_w[idx] = beta2 * v_w[idx] + (1.0 - beta2) * g * g;
                    let m_hat = m_w[idx] / b1_corr;
                    let v_hat = v_w[idx] / b2_corr;
                    weights[idx] =
                        weights[idx] * (1.0 - lr_decay) - lr * m_hat / (v_hat.sqrt() + eps);
                }
            }
        }
    }

    (weights, bias)
}

fn train_dense_multinomial(
    x_rows: &[Vec<f32>],
    y: &[usize],
    soft_targets: Option<&[Vec<f64>]>,
    dim: usize,
    num_classes: usize,
    cfg: &LinearTrainConfig,
    alpha_soft: f64,
) -> (Vec<Vec<f32>>, Vec<f32>) {
    let mut weights = vec![vec![0.0f32; dim]; num_classes];
    let mut bias = vec![0.0f32; num_classes];
    if x_rows.is_empty() || dim == 0 || num_classes == 0 {
        return (weights, bias);
    }

    let n = x_rows.len();
    let lambda = (1.0 / (cfg.c_reg.max(1e-4) * n as f64)) as f32;
    let batch_size = cfg.batch_size.min(n).max(1);
    let mut m_w = vec![0.0f32; num_classes * dim];
    let mut v_w = vec![0.0f32; num_classes * dim];
    let mut m_b = vec![0.0f32; num_classes];
    let mut v_b = vec![0.0f32; num_classes];
    let mut order: Vec<usize> = (0..n).collect();
    let mut rng = SplitMix64::new(cfg.seed);
    let mut step = 0usize;

    for epoch in 0..cfg.epochs {
        rng.shuffle(&mut order);
        let lr = (cfg.learning_rate
            * 0.5
            * (1.0 + (std::f64::consts::PI * epoch as f64 / cfg.epochs.max(1) as f64).cos()))
        .max(cfg.learning_rate * 0.05) as f32;

        for chunk in order.chunks(batch_size) {
            step += 1;
            let bs = chunk.len() as f32;
            let mut g_w = vec![0.0f32; num_classes * dim];
            let mut g_b = vec![0.0f32; num_classes];

            for &idx in chunk {
                let x = &x_rows[idx];
                let mut logits = vec![0.0f64; num_classes];
                for c in 0..num_classes {
                    logits[c] =
                        SimdFeatureVectorizer::dot_product(&weights[c], x) as f64 + bias[c] as f64;
                }
                let probs = softmax_f64(&logits);
                let target = y[idx];
                for c in 0..num_classes {
                    let hard_g = probs[c] - if c == target { 1.0 } else { 0.0 };
                    let diff = if let Some(soft) = soft_targets {
                        let soft_g = probs[c] - soft[idx][c];
                        (((1.0 - alpha_soft) * hard_g + alpha_soft * soft_g) as f32) / bs
                    } else {
                        (hard_g as f32) / bs
                    };
                    g_b[c] += diff;
                    let gw_row = &mut g_w[c * dim..(c + 1) * dim];
                    for (g, &xv) in gw_row.iter_mut().zip(x.iter()) {
                        *g += diff * xv;
                    }
                }
            }

            for c in 0..num_classes {
                let gw_row = &mut g_w[c * dim..(c + 1) * dim];
                for (g, &w) in gw_row.iter_mut().zip(weights[c].iter()) {
                    *g += lambda * w;
                }
            }

            let mut flat_w: Vec<f32> = weights.iter().flat_map(|r| r.iter().copied()).collect();
            adam_update(&mut flat_w, &g_w, &mut m_w, &mut v_w, lr, step);
            adam_update(&mut bias, &g_b, &mut m_b, &mut v_b, lr, step);
            for c in 0..num_classes {
                weights[c].copy_from_slice(&flat_w[c * dim..(c + 1) * dim]);
            }
        }
    }

    (weights, bias)
}

fn adam_update(
    params: &mut [f32],
    grads: &[f32],
    m: &mut [f32],
    v: &mut [f32],
    lr: f32,
    step: usize,
) {
    let beta1 = 0.9f32;
    let beta2 = 0.999f32;
    let b1_corr = 1.0 - beta1.powi(step as i32);
    let b2_corr = 1.0 - beta2.powi(step as i32);
    let eps = 1e-8f32;
    for i in 0..params.len() {
        let g = grads[i];
        m[i] = beta1 * m[i] + (1.0 - beta1) * g;
        v[i] = beta2 * v[i] + (1.0 - beta2) * g * g;
        let m_hat = m[i] / b1_corr;
        let v_hat = v[i] / b2_corr;
        params[i] -= lr * m_hat / (v_hat.sqrt() + eps);
    }
}

pub fn softmax_f64(logits: &[f64]) -> Vec<f64> {
    if logits.is_empty() {
        return Vec::new();
    }
    let max_l = logits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let exps: Vec<f64> = logits.iter().map(|&z| (z - max_l).exp()).collect();
    let sum: f64 = exps.iter().sum::<f64>().max(1e-15);
    exps.into_iter().map(|e| e / sum).collect()
}

pub fn prediction_from_logits(
    classes: &[String],
    logits: &[f64],
    min_prob: f64,
    novelty: f64,
) -> ClassifierPrediction {
    let probs = softmax_f64(logits);
    let mut ranked: Vec<(usize, f64)> = probs.iter().copied().enumerate().collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| classes[a.0].cmp(&classes[b.0]))
    });
    let best_idx = ranked[0].0;
    let best_p = ranked[0].1;
    let second_p = ranked.get(1).map(|x| x.1).unwrap_or(0.0);
    let margin = (best_p - second_p).max(0.0);
    let abstained = best_p < min_prob;
    let mut prob_map = BTreeMap::new();
    for (i, c) in classes.iter().enumerate() {
        prob_map.insert(c.clone(), probs[i]);
    }
    ClassifierPrediction {
        label: if abstained {
            String::new()
        } else {
            classes[best_idx].clone()
        },
        confidence: best_p,
        margin,
        novelty: if novelty > 0.0 {
            novelty
        } else {
            (1.0 - best_p).clamp(0.0, 1.0)
        },
        abstained,
        probabilities: prob_map,
    }
}

fn empty_prediction() -> ClassifierPrediction {
    ClassifierPrediction {
        label: String::new(),
        confidence: 0.0,
        margin: 0.0,
        novelty: 1.0,
        abstained: true,
        probabilities: BTreeMap::new(),
    }
}

fn argmax_f64(vals: &[f64]) -> usize {
    let mut best = 0usize;
    let mut best_v = f64::NEG_INFINITY;
    for (i, &v) in vals.iter().enumerate() {
        if v > best_v {
            best_v = v;
            best = i;
        }
    }
    best
}

fn entropy_f64(probs: &[f64]) -> f64 {
    let mut h = 0.0;
    for &p in probs {
        if p > 1e-12 {
            h -= p * p.ln();
        }
    }
    h
}

fn hash_u64(seed: u64, x: u64) -> u64 {
    let mut z = seed ^ x.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_signed_f32(&mut self) -> f32 {
        let u = (self.next_u64() >> 40) as f32 / ((1u64 << 24) as f32);
        u * 2.0 - 1.0
    }

    fn shuffle(&mut self, slice: &mut [usize]) {
        for i in (1..slice.len()).rev() {
            let j = (self.next_u64() as usize) % (i + 1);
            slice.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_linear_and_distilled_student_generalize_on_toy_intents() {
        let texts = [
            "my card has not arrived yet",
            "when will my replacement card arrive",
            "waiting on card delivery for two weeks",
            "I forgot my account password",
            "cannot reset my pin and login fails",
            "reset password link did not work",
        ];
        let labels = [
            "card_arrival",
            "card_arrival",
            "card_arrival",
            "password_reset",
            "password_reset",
            "password_reset",
        ];
        let cfg = LinearTrainConfig {
            c_reg: 4.0,
            epochs: 60,
            learning_rate: 0.1,
            batch_size: 4,
            seed: 7,
        };
        let clf = SparseLinearClassifier::fit(
            &texts,
            &labels,
            SparseFeatureConfig::word_and_char_student(),
            &cfg,
        );
        let p1 = clf.predict("still waiting for my card in the mail");
        assert_eq!(p1.label, "card_arrival");
        let p2 = clf.predict("login fails after password reset");
        assert_eq!(p2.label, "password_reset");

        // Soft distillation onto a fresh student without passing hard labels.
        let soft: Vec<Vec<f64>> = texts
            .iter()
            .map(|t| {
                let pred = clf.predict(t);
                clf.classes.iter().map(|c| pred.probabilities[c]).collect()
            })
            .collect();
        let student = SparseLinearClassifier::fit_distilled(
            &texts,
            clf.classes.clone(),
            SparseDistillSpec {
                teacher_probs: &soft,
                hard_labels: None,
                alpha_soft: 1.0,
                temperature: 2.0,
            },
            SparseFeatureConfig::word_tfidf(),
            &cfg,
        );
        assert_eq!(
            student.predict("card delivery delayed").label,
            "card_arrival"
        );
    }

    #[test]
    fn knn_and_multi_prototype_and_active_learning_work() {
        let vecs = vec![
            vec![1.0, 0.0, 0.0, 0.0],
            vec![0.9, 0.2, 0.0, 0.0],
            vec![0.0, 1.0, 0.0, 0.0],
            vec![0.0, 0.9, 0.2, 0.0],
        ];
        let labels = ["a", "a", "b", "b"];
        let knn = NearestExampleClassifier::fit(&vecs, &labels, 2, 0.1, 0.3, 0.0);
        assert_eq!(knn.predict(&[0.95, 0.1, 0.0, 0.0]).label, "a");
        // Orthogonal OOD vector abstains.
        assert!(knn.predict(&[0.0, 0.0, 1.0, 0.0]).abstained);

        let mp = MultiPrototypeClassifier::fit(&vecs, &labels, 2, 0.95, 0.5, 0.1, 0.3);
        assert_eq!(mp.predict(&[0.05, 0.95, 0.0, 0.0]).label, "b");
        assert!(mp.predict(&[0.0, 0.0, 0.0, 1.0]).abstained);

        let dense_lin = DenseLinearClassifier::fit(
            &vecs,
            &labels,
            &LinearTrainConfig {
                epochs: 40,
                ..LinearTrainConfig::default()
            },
        );
        assert_eq!(dense_lin.predict(&[0.95, 0.05, 0.0, 0.0]).label, "a");

        let mlp = DenseMlpClassifier::fit(&vecs, &labels, 8, 1e-3, 50, 0.1, 11);
        assert_eq!(mlp.predict(&[0.05, 0.95, 0.0, 0.0]).label, "b");

        let picked = select_active_batch(
            ActiveQueryStrategy::HybridUncertaintyDiversity,
            &[0, 1, 2],
            &[vec![0.5, 0.5], vec![0.99, 0.01], vec![0.55, 0.45]],
            &[
                vec![0.7, 0.7, 0.0, 0.0],
                vec![1.0, 0.0, 0.0, 0.0],
                vec![0.0, 0.0, 1.0, 0.0],
            ],
            &[vec![1.0, 0.0, 0.0, 0.0]],
            2,
            11,
        );
        assert_eq!(picked.len(), 2);
        assert!(picked.contains(&0));
        assert!(picked.contains(&2));
    }
}
