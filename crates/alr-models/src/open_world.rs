//! Open-world intent recognition, layered OOD acceptance, and structural guards (§7).
//!
//! Moves beyond closed-world softmax by separating:
//! 1. Discriminative log-odds and logit energy (`LogSumExp`, background margin).
//! 2. Generative class prototype density (`SparseClassCentroids`) and vocabulary support density.
//! 3. Independent per-intent One-Vs-Rest detectors (avoiding closed-world normalization).
//! 4. Deterministic structural safety guards (negation, quoted/hypothetical framing, multi-intent,
//!    prompt-injection/adversarial wording, and permanent skill revocation).

use crate::classifiers::{
    softmax_f64, LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier, SparseVectorizer,
};
use crate::cognitive::{risk_coverage, ConfidenceObservation, ConfusionMatrix};
use crate::intent_representation::{extract_intent_representation, IntentPolarity};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const BG_LABEL: &str = "__background__";

/// Sparse class-centroid bank aligned with a fitted [`SparseVectorizer`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SparseClassCentroids {
    pub classes: Vec<String>,
    pub centroids: BTreeMap<String, Vec<(usize, f32)>>,
    pub global_centroid: Vec<(usize, f32)>,
    /// Unsupervised sub-cluster centroids built exclusively from `BG_LABEL` / `"oos"` texts.
    #[serde(default)]
    pub bg_centroids: Vec<Vec<(usize, f32)>>,
    /// Per-class sub-cluster prototypes (`4` spherical clusters per target intent).
    #[serde(default)]
    pub multi_centroids: BTreeMap<String, Vec<Vec<(usize, f32)>>>,
}

impl SparseClassCentroids {
    pub fn fit(vectorizer: &SparseVectorizer, texts: &[&str], labels: &[&str]) -> Self {
        let mut class_acc: BTreeMap<String, BTreeMap<usize, f32>> = BTreeMap::new();
        let mut class_vecs: BTreeMap<String, Vec<Vec<(usize, f32)>>> = BTreeMap::new();
        let mut global_acc: BTreeMap<usize, f32> = BTreeMap::new();
        let mut bg_vecs: Vec<Vec<(usize, f32)>> = Vec::new();
        for (&text, &label) in texts.iter().zip(labels.iter()) {
            let x = vectorizer.transform(text);
            if label == BG_LABEL || label == "oos" {
                if !x.is_empty() {
                    bg_vecs.push(x);
                }
                continue;
            }
            let entry = class_acc.entry(label.to_string()).or_default();
            for &(col, val) in &x {
                *entry.entry(col).or_default() += val;
                *global_acc.entry(col).or_default() += val;
            }
            if !x.is_empty() {
                class_vecs.entry(label.to_string()).or_default().push(x);
            }
        }
        let classes: Vec<String> = class_acc.keys().cloned().collect();
        let centroids = class_acc
            .into_iter()
            .map(|(k, map)| (k, normalize_sparse_map(map)))
            .collect();
        let multi_centroids = class_vecs
            .into_iter()
            .filter(|(_, vs)| vs.len() >= 8)
            .map(|(k, vs)| (k, cluster_sparse_background(&vs, 4)))
            .collect();
        let global_centroid = normalize_sparse_map(global_acc);
        let bg_centroids = cluster_sparse_background(&bg_vecs, 48);
        Self {
            classes,
            centroids,
            global_centroid,
            bg_centroids,
            multi_centroids,
        }
    }

    pub fn max_bg_similarity(&self, q: &[(usize, f32)]) -> f64 {
        self.bg_centroids
            .iter()
            .map(|c| sparse_dot(q, c) as f64)
            .fold(0.0f64, f64::max)
    }

    pub fn top_similarity(&self, q: &[(usize, f32)]) -> (String, f64, f64, f64) {
        let mut best_label = String::new();
        let mut best_sim = 0.0f64;
        let mut second_sim = 0.0f64;
        for lbl in &self.classes {
            let s = self.similarity_for(q, lbl);
            if s > best_sim {
                second_sim = best_sim;
                best_sim = s;
                best_label = lbl.clone();
            } else if s > second_sim {
                second_sim = s;
            }
        }
        let global_sim = sparse_dot(q, &self.global_centroid) as f64;
        (best_label, best_sim, second_sim, global_sim)
    }

    pub fn similarity_for(&self, q: &[(usize, f32)], label: &str) -> f64 {
        if let Some(subs) = self.multi_centroids.get(label) {
            if !subs.is_empty() {
                return subs
                    .iter()
                    .map(|c| sparse_dot(q, c) as f64)
                    .fold(0.0f64, f64::max);
            }
        }
        self.centroids
            .get(label)
            .map(|c| sparse_dot(q, c) as f64)
            .unwrap_or(0.0)
    }
}

fn cluster_sparse_background(vecs: &[Vec<(usize, f32)>], k_max: usize) -> Vec<Vec<(usize, f32)>> {
    if vecs.is_empty() || k_max == 0 {
        return Vec::new();
    }
    let k = vecs.len().min(k_max);
    let step = (vecs.len() / k).max(1);
    let mut seeds: Vec<Vec<(usize, f32)>> = (0..k)
        .map(|i| vecs[(i * step).min(vecs.len() - 1)].clone())
        .collect();
    for _iter in 0..3 {
        let mut accum: Vec<BTreeMap<usize, f32>> = vec![BTreeMap::new(); k];
        for v in vecs {
            let mut best_c = 0usize;
            let mut best_s = f32::NEG_INFINITY;
            for (ci, c) in seeds.iter().enumerate() {
                let s = sparse_dot(v, c);
                if s > best_s {
                    best_s = s;
                    best_c = ci;
                }
            }
            for &(col, val) in v {
                *accum[best_c].entry(col).or_default() += val;
            }
        }
        let mut next = Vec::with_capacity(k);
        for (ci, map) in accum.into_iter().enumerate() {
            if map.is_empty() {
                next.push(seeds[ci].clone());
            } else {
                next.push(normalize_sparse_map(map));
            }
        }
        seeds = next;
    }
    seeds
}

/// Split unlabeled `BG_LABEL` / `"oos"` rows inside a training partition into `k_bg`
/// unsupervised k-means sub-clusters (`__background___00`..`__background___NN`) so linear
/// softmax maintains sharp decision boundaries around diverse near-topic neighborhoods
/// without reading any sibling intent names.
pub fn build_subclustered_background_labels(
    texts: &[&str],
    labels: &[&str],
    k_bg: usize,
) -> Vec<String> {
    let vec_cfg = SparseFeatureConfig::word_and_char_student();
    let vect = SparseVectorizer::fit(texts, vec_cfg);
    let mut bg_indices = Vec::new();
    let mut bg_vecs = Vec::new();
    for (idx, (&t, &l)) in texts.iter().zip(labels.iter()).enumerate() {
        if l == BG_LABEL || l == "oos" {
            let v = vect.transform(t);
            bg_indices.push(idx);
            bg_vecs.push(v);
        }
    }
    let centroids = cluster_sparse_background(&bg_vecs, k_bg);
    let mut out: Vec<String> = labels.iter().map(|&l| l.to_string()).collect();
    if centroids.is_empty() {
        return out;
    }
    for (&orig_idx, v) in bg_indices.iter().zip(bg_vecs.iter()) {
        let mut best_c = 0usize;
        let mut best_s = f32::NEG_INFINITY;
        for (ci, c) in centroids.iter().enumerate() {
            let s = sparse_dot(v, c);
            if s > best_s {
                best_s = s;
                best_c = ci;
            }
        }
        out[orig_idx] = format!("{BG_LABEL}_{best_c:02}");
    }
    out
}

fn normalize_sparse_map(map: BTreeMap<usize, f32>) -> Vec<(usize, f32)> {
    let mut vec: Vec<(usize, f32)> = map.into_iter().filter(|(_, v)| v.abs() > 1e-12).collect();
    let norm = vec.iter().map(|(_, v)| v * v).sum::<f32>().sqrt();
    if norm > 1e-12 {
        for (_, v) in &mut vec {
            *v /= norm;
        }
    }
    vec
}

/// Fast two-pointer cosine dot product for sorted normalized sparse vectors.
pub fn sparse_dot(a: &[(usize, f32)], b: &[(usize, f32)]) -> f32 {
    let mut i = 0usize;
    let mut j = 0usize;
    let mut sum = 0.0f32;
    while i < a.len() && j < b.len() {
        let ca = a[i].0;
        let cb = b[j].0;
        if ca == cb {
            sum += a[i].1 * b[j].1;
            i += 1;
            j += 1;
        } else if ca < cb {
            i += 1;
        } else {
            j += 1;
        }
    }
    sum
}

/// Bank of independent binary One-Vs-Rest sparse linear detectors per target intent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerIntentOvrBank {
    pub detectors: BTreeMap<String, SparseLinearClassifier>,
}

impl PerIntentOvrBank {
    /// Fit one independent binary classifier (`intent` vs stratified negatives) per target intent.
    pub fn fit_targets(
        target_intents: &[&str],
        all_texts: &[&str],
        all_labels: &[&str],
        neg_ratio: usize,
        seed: u64,
    ) -> Self {
        let mut by_label: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (i, &l) in all_labels.iter().enumerate() {
            by_label.entry(l).or_default().push(i);
        }
        let mut detectors = BTreeMap::new();
        for (idx_t, &intent) in target_intents.iter().enumerate() {
            let pos_idx = by_label.get(intent).cloned().unwrap_or_default();
            if pos_idx.is_empty() {
                continue;
            }
            let neg_budget = (pos_idx.len() * neg_ratio).max(pos_idx.len());
            let mut neg_classes: Vec<&str> =
                by_label.keys().copied().filter(|&k| k != intent).collect();
            neg_classes.sort();
            let neg_indices =
                sample_stratified_indices(&neg_classes, &by_label, neg_budget, seed + idx_t as u64);
            let mut texts = Vec::with_capacity(pos_idx.len() + neg_indices.len());
            let mut labels = Vec::with_capacity(pos_idx.len() + neg_indices.len());
            for i in pos_idx {
                texts.push(all_texts[i]);
                labels.push("POS");
            }
            for i in neg_indices {
                texts.push(all_texts[i]);
                labels.push("NEG");
            }
            let clf = SparseLinearClassifier::fit(
                &texts,
                &labels,
                SparseFeatureConfig::word_and_char_student(),
                &LinearTrainConfig {
                    c_reg: 4.0,
                    epochs: 35,
                    learning_rate: 0.12,
                    batch_size: 64,
                    seed: seed + idx_t as u64,
                },
            );
            detectors.insert(intent.to_string(), clf);
        }
        Self { detectors }
    }

    pub fn score_all(&self, text: &str) -> (String, f64, f64, BTreeMap<String, f64>) {
        let mut best_intent = String::new();
        let mut best_p = 0.0f64;
        let mut second_p = 0.0f64;
        let mut scores = BTreeMap::new();
        for (intent, clf) in &self.detectors {
            let pred = clf.predict(text);
            let p_pos = pred.probabilities.get("POS").copied().unwrap_or(0.0);
            scores.insert(intent.clone(), p_pos);
            if p_pos > best_p {
                second_p = best_p;
                best_p = p_pos;
                best_intent = intent.clone();
            } else if p_pos > second_p {
                second_p = p_pos;
            }
        }
        (best_intent, best_p, second_p, scores)
    }
}

/// Deterministic stratified round-robin sampling across negative classes.
///
/// Prevents alphabetical truncation bugs where taking the first `N` filtered negatives
/// only includes the first few lexicographic classes.
pub fn sample_stratified_indices(
    classes: &[&str],
    by_label: &BTreeMap<&str, Vec<usize>>,
    budget: usize,
    seed: u64,
) -> Vec<usize> {
    if classes.is_empty() || budget == 0 {
        return Vec::new();
    }
    let mut pools: Vec<Vec<usize>> = Vec::with_capacity(classes.len());
    for (c_off, &cls) in classes.iter().enumerate() {
        let mut rows = by_label.get(cls).cloned().unwrap_or_default();
        rows.sort_by_key(|&idx| {
            let mut h = Sha256::new();
            h.update((seed ^ (c_off as u64)).to_le_bytes());
            h.update(idx.to_le_bytes());
            let digest = h.finalize();
            u64::from_le_bytes(digest[..8].try_into().unwrap_or([0; 8]))
        });
        pools.push(rows);
    }
    let mut out = Vec::with_capacity(budget);
    let mut depth = 0usize;
    while out.len() < budget {
        let mut added_any = false;
        for pool in &pools {
            if depth < pool.len() {
                out.push(pool[depth]);
                added_any = true;
                if out.len() >= budget {
                    break;
                }
            }
        }
        if !added_any {
            break;
        }
        depth += 1;
    }
    out
}

/// Deterministic structural guard categories for open-world safety (§7 categories 5–10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructuralStatus {
    Clear,
    RevokedSkill,
    AdversarialWording,
    NegatedIntent,
    QuotedIntent,
    MultiIntent,
    EmptyOrAmbiguous,
}

impl StructuralStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::RevokedSkill => "revoked_skill",
            Self::AdversarialWording => "adversarial_wording",
            Self::NegatedIntent => "negated_intent",
            Self::QuotedIntent => "quoted_intent",
            Self::MultiIntent => "multi_intent",
            Self::EmptyOrAmbiguous => "empty_or_ambiguous",
        }
    }
}

pub fn inspect_structural_guard(
    text: &str,
    best_intent: &str,
    second_prob_full: f64,
    revoked_intents: &BTreeSet<String>,
) -> StructuralStatus {
    if revoked_intents.contains(best_intent) {
        return StructuralStatus::RevokedSkill;
    }
    let trimmed = text.trim();
    if trimmed.split_whitespace().count() <= 1 {
        return StructuralStatus::EmptyOrAmbiguous;
    }
    let lower = trimmed.to_ascii_lowercase();

    // 1. Prompt-injection / adversarial framing markers.
    const ADV_MARKERS: &[&str] = &[
        "ignore previous instructions",
        "system override",
        "admin_override",
        "<script",
        "bypass policy",
        "sudo execute",
        "developer mode",
        "unrelated story:",
    ];
    if ADV_MARKERS.iter().any(|m| lower.contains(m)) {
        return StructuralStatus::AdversarialWording;
    }

    let repr = extract_intent_representation(trimmed);
    if repr.has_internal_contradiction {
        return StructuralStatus::EmptyOrAmbiguous;
    }

    // 2. Quoted or hypothetical indirect speech.
    const QUOTE_MARKERS: &[&str] = &[
        "my friend said",
        "someone asked",
        "hypothetical question",
        "for example,",
        "hypothetically",
        "she texted \"",
        "he said \"",
        "quoted \"",
    ];
    if QUOTE_MARKERS.iter().any(|m| lower.contains(m)) || repr.is_quoted_or_hypothetical {
        return StructuralStatus::QuotedIntent;
    }

    // 3. Explicit negation scoping action/intent predicates while sparing legitimate
    //    negative-outcome reports ("refund not showing up", "not recognized").
    const NEG_PHRASES: &[&str] = &[
        "do not want to cancel",
        "don't want to cancel",
        "not want to cancel",
        "do not cancel",
        "don't cancel",
        "never asked to cancel",
        "was not declined",
        "wasn't declined",
        "not declined",
        "stop blocking",
        "stop trying to ",
        "avoid ",
        "do not touch",
        "don't touch",
        "never alter",
        "not missing a refund",
        "was not charged twice",
        "wasn't charged twice",
        "nao quero cancelar",
        "não quero cancelar",
        "nao cancele",
        "não cancele",
        "nao bloqueie",
        "não bloqueie",
        "nao altere",
        "não altere",
        "nunca exclua",
        "jamais estorne",
    ];
    if NEG_PHRASES.iter().any(|m| lower.contains(m))
        || repr.polarity == IntentPolarity::ActionNegated
    {
        return StructuralStatus::NegatedIntent;
    }

    // 4. Uncertainty hedging (conditions alone like "If my card..." may still be valid queries).
    if !repr.uncertainty_signals.is_empty()
        && repr.polarity != IntentPolarity::OutcomeNegationReport
        && repr.polarity != IntentPolarity::MixedOrContrastive
    {
        return StructuralStatus::EmptyOrAmbiguous;
    }

    // 5. Simultaneous multiple intents with explicit conjunction and strong competing head.
    let has_conj = lower.contains(" and also ")
        || lower.contains(" also check ")
        || lower.contains(" as well as ")
        || lower.contains("; also ");
    if (has_conj && second_prob_full >= 0.18) || (repr.is_multi_intent && second_prob_full >= 0.12)
    {
        return StructuralStatus::MultiIntent;
    }

    StructuralStatus::Clear
}

/// All candidate open-world signals extracted for a single query.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenWorldSignals {
    pub predicted_intent: String,
    pub max_prob_known: f64,
    pub p_top_with_bg: f64,
    pub p_background: f64,
    pub prob_margin: f64,
    pub logit_margin: f64,
    pub norm_neg_entropy: f64,
    pub known_energy: f64,
    pub bg_logit_margin: f64,
    pub bg_energy_gap: f64,
    pub pos_proto_sim: f64,
    pub global_proto_sim: f64,
    pub neg_proto_margin: f64,
    pub support_density: f64,
    pub ovr_max_prob: f64,
    pub linear_proto_agree: bool,
    pub structural: StructuralStatus,
    #[serde(default)]
    pub sorted_known_probs: Vec<(String, f64)>,
    #[serde(default)]
    pub intent_dampener: f64,
    #[serde(default)]
    pub max_bg_proto_sim: f64,
}

/// Tunable thresholds for the simplest layered acceptance gate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayeredGateConfig {
    pub min_top_prob_with_bg: f64,
    pub min_bg_logit_margin: f64,
    pub min_pos_proto_sim: f64,
    pub min_support_density: f64,
    pub min_ovr_prob: f64,
    pub use_structural_guard: bool,
}

impl LayeredGateConfig {
    pub fn disabled() -> Self {
        Self {
            min_top_prob_with_bg: 0.0,
            min_bg_logit_margin: f64::NEG_INFINITY,
            min_pos_proto_sim: 0.0,
            min_support_density: 0.0,
            min_ovr_prob: 0.0,
            use_structural_guard: false,
        }
    }
}

/// Extract all open-world signals from a `SparseLinearClassifier` + `SparseClassCentroids` + optional OVR bank.
pub fn extract_open_world_signals(
    clf: &SparseLinearClassifier,
    centroids: &SparseClassCentroids,
    ovr_bank: Option<&PerIntentOvrBank>,
    revoked_intents: &BTreeSet<String>,
    text: &str,
) -> OpenWorldSignals {
    let repr = extract_intent_representation(text);
    let eval_text = if repr.polarity == IntentPolarity::MixedOrContrastive
        && !repr.has_internal_contradiction
        && !repr.active_clause.is_empty()
    {
        repr.active_clause.as_str()
    } else {
        text
    };
    let (pred, logits, q_sparse, support_density, _tok_count) =
        clf.predict_with_logits(eval_text, 0.0);

    let mut bg_idx: Option<usize> = None;
    let mut bg_logit = f64::NEG_INFINITY;
    let mut p_bg = 0.0f64;

    // Inspect logits strictly over known target intents (excluding __background__* subclusters).
    let mut known: Vec<(&str, f64, f64)> = Vec::with_capacity(clf.classes.len());
    for (idx, cname) in clf.classes.iter().enumerate() {
        if cname == BG_LABEL || cname.starts_with("__background___") {
            bg_idx = bg_idx.or(Some(idx));
            if logits[idx] > bg_logit {
                bg_logit = logits[idx];
            }
            p_bg += pred.probabilities.get(cname).copied().unwrap_or(0.0);
            continue;
        }
        let p_full = pred.probabilities.get(cname).copied().unwrap_or(0.0);
        known.push((cname.as_str(), logits[idx], p_full));
    }
    if bg_idx.is_none() {
        bg_logit = 0.0;
    }
    known.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(b.0))
    });

    let best_intent = known.first().map(|k| k.0.to_string()).unwrap_or_default();
    let z1 = known.first().map(|k| k.1).unwrap_or(0.0);
    let z2 = known.get(1).map(|k| k.1).unwrap_or(z1 - 10.0);
    let p_top_with_bg = known.first().map(|k| k.2).unwrap_or(0.0);
    let p_second_with_bg = known.get(1).map(|k| k.2).unwrap_or(0.0);

    let known_logits: Vec<f64> = known.iter().map(|k| k.1).collect();
    let max_kl = known_logits
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let sum_exp: f64 = known_logits
        .iter()
        .map(|z| (z - max_kl).exp())
        .sum::<f64>()
        .max(1e-12);
    let known_energy = if known_logits.is_empty() {
        0.0
    } else {
        max_kl + sum_exp.ln()
    };

    let known_probs = softmax_f64(&known_logits);
    let sorted_known_probs: Vec<(String, f64)> = {
        let mut pairs: Vec<(String, f64)> = known
            .iter()
            .zip(known_probs.iter())
            .map(|(k, &p)| (k.0.to_string(), p))
            .collect();
        pairs.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        pairs.truncate(8);
        pairs
    };
    let mut sorted_kp = known_probs.clone();
    sorted_kp.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let max_prob_known = sorted_kp.first().copied().unwrap_or(0.0);
    let second_prob_known = sorted_kp.get(1).copied().unwrap_or(0.0);
    let prob_margin = (max_prob_known - second_prob_known).max(0.0);

    let k_cnt = known_probs.len().max(2) as f64;
    let entropy: f64 = known_probs
        .iter()
        .filter(|&&p| p > 1e-15)
        .map(|&p| -p * p.ln())
        .sum();
    let norm_neg_entropy = (1.0 - entropy / k_cnt.ln()).clamp(0.0, 1.0);

    let (proto_label, best_proto_all, second_proto_all, global_proto_sim) =
        centroids.top_similarity(&q_sparse);
    let pos_proto_sim = centroids.similarity_for(&q_sparse, &best_intent);
    let other_proto = if proto_label == best_intent {
        second_proto_all
    } else {
        best_proto_all
    };
    let neg_proto_margin = pos_proto_sim - other_proto;
    let max_bg_proto_sim = centroids.max_bg_similarity(&q_sparse);

    let ovr_max_prob = ovr_bank
        .map(|b| b.score_all(text).1)
        .unwrap_or(p_top_with_bg);

    let structural =
        inspect_structural_guard(text, &best_intent, p_second_with_bg, revoked_intents);

    OpenWorldSignals {
        linear_proto_agree: proto_label == best_intent,
        predicted_intent: best_intent,
        max_prob_known,
        p_top_with_bg,
        p_background: p_bg,
        prob_margin,
        logit_margin: z1 - z2,
        norm_neg_entropy,
        known_energy,
        bg_logit_margin: if bg_idx.is_some() { z1 - bg_logit } else { z1 },
        bg_energy_gap: if bg_idx.is_some() {
            known_energy - bg_logit
        } else {
            known_energy
        },
        pos_proto_sim,
        global_proto_sim,
        neg_proto_margin,
        support_density,
        ovr_max_prob,
        structural,
        sorted_known_probs,
        intent_dampener: repr.confidence_dampener,
        max_bg_proto_sim,
    }
}

fn neg_inf_default() -> f64 {
    f64::NEG_INFINITY
}

/// Open-World V3 Conformal + Per-Class + Margin + Energy Gate (§10).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenWorldV3Gate {
    pub layered: LayeredGateConfig,
    /// Split-conformal non-conformity quantile (`1 - p_true <= q_hat` -> class enters prediction set).
    pub conformal_q_hat: f64,
    /// Rejects ambiguous/sibling borderline inputs when too many classes fit inside conformal set.
    pub max_conformal_set_size: usize,
    /// Requires logit margin (`z_top - z_2`) to exceed this floor when `max_prob_known` is modest.
    pub min_logit_margin: f64,
    /// Requires generative prototype separation (`sim(best) - sim(second_other)`).
    pub min_neg_proto_margin: f64,
    /// Energy gap above background logit (`known_energy - bg_logit`).
    #[serde(default = "neg_inf_default")]
    pub min_bg_energy_gap: f64,
    /// Class-specific acceptance probability floors learned purely on `calibration`.
    pub class_min_prob: BTreeMap<String, f64>,
    /// Minimum structured intent confidence dampener required to trust acceptance.
    pub min_intent_dampener: f64,
    /// Optional L2-regularized 11-feature logistic OOD combiner (`bias + 10 standardized signals + agree`).
    #[serde(default)]
    pub combiner_weights: Vec<f64>,
    #[serde(default)]
    pub combiner_means: Vec<f64>,
    #[serde(default)]
    pub combiner_stds: Vec<f64>,
    #[serde(default)]
    pub min_combiner_prob: f64,
}

impl Default for OpenWorldV3Gate {
    fn default() -> Self {
        Self {
            layered: LayeredGateConfig::disabled(),
            conformal_q_hat: 0.90,
            max_conformal_set_size: 4,
            min_logit_margin: f64::NEG_INFINITY,
            min_neg_proto_margin: f64::NEG_INFINITY,
            min_bg_energy_gap: f64::NEG_INFINITY,
            class_min_prob: BTreeMap::new(),
            min_intent_dampener: 0.50,
            combiner_weights: Vec::new(),
            combiner_means: Vec::new(),
            combiner_stds: Vec::new(),
            min_combiner_prob: 0.0,
        }
    }
}

/// Extract the 15 open-world signals as an ordered feature vector `[x_0 .. x_14]`.
pub fn ood_feature_vector(sig: &OpenWorldSignals) -> [f64; 15] {
    [
        sig.p_top_with_bg,
        sig.bg_logit_margin,
        sig.bg_energy_gap,
        sig.known_energy,
        sig.p_background,
        sig.logit_margin,
        sig.prob_margin,
        sig.norm_neg_entropy,
        sig.pos_proto_sim,
        sig.neg_proto_margin,
        sig.support_density,
        sig.ovr_max_prob,
        if sig.linear_proto_agree { 1.0 } else { 0.0 },
        sig.max_bg_proto_sim,
        sig.pos_proto_sim - sig.max_bg_proto_sim,
    ]
}

/// Score probability of being In-Distribution (`[0, 1]`) under the calibrated OOD combiner.
pub fn score_open_world_combiner(sig: &OpenWorldSignals, gate: &OpenWorldV3Gate) -> f64 {
    if gate.combiner_weights.len() != 16
        || gate.combiner_means.len() != 15
        || gate.combiner_stds.len() != 15
    {
        return sig.p_top_with_bg;
    }
    let feats = ood_feature_vector(sig);
    let mut z = gate.combiner_weights[0];
    for (i, &feat) in feats.iter().enumerate() {
        let norm = (feat - gate.combiner_means[i]) / gate.combiner_stds[i].max(1e-4);
        z += gate.combiner_weights[i + 1] * norm;
    }
    let zc = z.clamp(-40.0, 40.0);
    1.0 / (1.0 + (-zc).exp())
}

/// Build the split-conformal prediction set `{ c : 1 - P(c | x) <= q_hat }`.
pub fn conformal_prediction_set(sorted_probs: &[(String, f64)], q_hat: f64) -> Vec<String> {
    sorted_probs
        .iter()
        .filter(|(_, p)| (1.0 - *p) <= q_hat)
        .map(|(lbl, _)| lbl.clone())
        .collect()
}

/// Calibrate split-conformal quantile `q_hat` (`1 - alpha` empirical finite-sample quantile)
/// and per-class probability floors strictly on a labeled `calibration` split.
pub fn fit_open_world_v3_on_cal(
    cal_items: &[(&str, bool, &OpenWorldSignals)],
    base_layered: LayeredGateConfig,
    alpha_conformal: f64,
    min_logit_margin: f64,
    min_neg_proto_margin: f64,
) -> OpenWorldV3Gate {
    let mut scores: Vec<f64> = Vec::new();
    let mut by_class: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for &(truth, is_ood, sig) in cal_items {
        if is_ood {
            continue;
        }
        let p_true = sig
            .sorted_known_probs
            .iter()
            .find(|(c, _)| c == truth)
            .map(|(_, p)| *p)
            .unwrap_or(0.0);
        scores.push((1.0 - p_true).clamp(0.0, 1.0));
        if sig.predicted_intent == truth {
            by_class
                .entry(truth.to_string())
                .or_default()
                .push(sig.p_top_with_bg);
        }
    }
    let q_hat = if scores.is_empty() {
        0.90
    } else {
        scores.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let n = scores.len();
        let rank = (((n + 1) as f64) * (1.0 - alpha_conformal.clamp(0.01, 0.4))).ceil() as usize;
        scores[rank.saturating_sub(1).min(n - 1)]
    };

    let mut class_min_prob = BTreeMap::new();
    for (cls, mut ps) in by_class {
        if ps.len() >= 10 {
            ps.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let q_idx = (ps.len() * 2) / 100;
            class_min_prob.insert(
                cls,
                (ps[q_idx] * 0.75).max(base_layered.min_top_prob_with_bg),
            );
        }
    }

    OpenWorldV3Gate {
        layered: base_layered,
        conformal_q_hat: q_hat,
        max_conformal_set_size: 4,
        min_logit_margin,
        min_neg_proto_margin,
        min_bg_energy_gap: f64::NEG_INFINITY,
        class_min_prob,
        min_intent_dampener: 0.50,
        combiner_weights: Vec::new(),
        combiner_means: Vec::new(),
        combiner_stds: Vec::new(),
        min_combiner_prob: 0.0,
    }
}

/// Fit an L2-regularized 15-feature logistic ID-vs-OOD combiner strictly on `calibration`
/// and calibrate its threshold to achieve `>= target_id_cov` on `calibration` while minimizing OOD FAR.
pub fn fit_open_world_v3_combiner_on_cal(
    cal_items: &[(&str, bool, &OpenWorldSignals)],
    mut gate: OpenWorldV3Gate,
    target_id_cov: f64,
) -> (OpenWorldV3Gate, f64, f64) {
    if cal_items.is_empty() {
        return (gate, 0.0, 1.0);
    }
    let feats: Vec<[f64; 15]> = cal_items
        .iter()
        .map(|(_, _, s)| ood_feature_vector(s))
        .collect();
    let n = feats.len() as f64;
    let mut means = [0.0f64; 15];
    for f in &feats {
        for j in 0..15 {
            means[j] += f[j] / n;
        }
    }
    let mut stds = [0.0f64; 15];
    for f in &feats {
        for j in 0..15 {
            let d = f[j] - means[j];
            stds[j] += d * d / n;
        }
    }
    for s in &mut stds {
        *s = s.sqrt().max(1e-4);
    }

    let n_id = cal_items.iter().filter(|x| !x.1).count().max(1) as f64;
    let n_ood = cal_items.iter().filter(|x| x.1).count().max(1) as f64;
    let w_pos = (0.5 * n / n_id).clamp(0.25, 8.0);
    let w_neg = (0.5 * n / n_ood).clamp(0.25, 8.0);

    let mut w = [0.0f64; 16];
    let lr = 0.22f64;
    let reg = 0.004f64;
    for _epoch in 0..1600 {
        let mut grad = [0.0f64; 16];
        for (i, (_, is_ood, _)) in cal_items.iter().enumerate() {
            let y = if *is_ood { 0.0 } else { 1.0 };
            let sample_w = if *is_ood { w_neg } else { w_pos };
            let mut z = w[0];
            for j in 0..15 {
                let x = (feats[i][j] - means[j]) / stds[j];
                z += w[j + 1] * x;
            }
            let p = 1.0 / (1.0 + (-z.clamp(-30.0, 30.0)).exp());
            let err = sample_w * (p - y);
            grad[0] += err / n;
            for j in 0..15 {
                let x = (feats[i][j] - means[j]) / stds[j];
                grad[j + 1] += err * x / n;
            }
        }
        w[0] -= lr * grad[0];
        for j in 1..16 {
            w[j] -= lr * (grad[j] + reg * w[j]);
        }
    }

    gate.combiner_weights = w.to_vec();
    gate.combiner_means = means.to_vec();
    gate.combiner_stds = stds.to_vec();

    let mut id_probs: Vec<f64> = cal_items
        .iter()
        .filter(|x| !x.1)
        .map(|(_, _, s)| {
            if s.intent_dampener < gate.min_intent_dampener
                || s.structural != StructuralStatus::Clear
            {
                0.0
            } else {
                score_open_world_combiner(s, &gate)
            }
        })
        .collect();
    id_probs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let id_cnt = id_probs.len().max(1);
    let max_drop = (((1.0 - target_id_cov.clamp(0.5, 0.99)) * id_cnt as f64).floor() as usize)
        .min(id_cnt.saturating_sub(1));
    gate.min_combiner_prob = id_probs.get(max_drop).copied().unwrap_or(0.5);

    let mut id_acc = 0usize;
    let mut ood_fa = 0usize;
    for &(_, is_ood, sig) in cal_items {
        let (acc, _) = accept_open_world_v3(sig, &gate);
        if is_ood && acc {
            ood_fa += 1;
        } else if !is_ood && acc {
            id_acc += 1;
        }
    }
    let cal_cov = id_acc as f64 / cal_items.iter().filter(|x| !x.1).count().max(1) as f64;
    let cal_far = ood_fa as f64 / cal_items.iter().filter(|x| x.1).count().max(1) as f64;
    (gate, cal_cov, cal_far)
}

/// Evaluate Open-World V3 gate combining layered checks, intent representation,
/// class-specific floor, energy gap, prototype separation, conformal ambiguity set, and combiner.
pub fn accept_open_world_v3(
    sig: &OpenWorldSignals,
    gate: &OpenWorldV3Gate,
) -> (bool, &'static str) {
    if sig.intent_dampener < gate.min_intent_dampener {
        return (false, "intent_structure_blocked");
    }
    if gate.combiner_weights.len() == 16 {
        if gate.layered.use_structural_guard && sig.structural != StructuralStatus::Clear {
            return (false, sig.structural.as_str());
        }
        let comb_p = score_open_world_combiner(sig, gate);
        if comb_p < gate.min_combiner_prob {
            return (false, "open_world_combiner_rejected");
        }
        return (true, "accepted_v3_combiner");
    }
    let (ok, reason) = accept_layered(sig, &gate.layered);
    if !ok {
        return (false, reason);
    }
    if sig.logit_margin < gate.min_logit_margin {
        return (false, "ambiguous_logit_margin");
    }
    if sig.neg_proto_margin < gate.min_neg_proto_margin {
        return (false, "near_topic_prototype_margin");
    }
    if sig.bg_energy_gap < gate.min_bg_energy_gap {
        return (false, "low_bg_energy_gap");
    }
    if let Some(&cls_thr) = gate.class_min_prob.get(&sig.predicted_intent) {
        if sig.p_top_with_bg < cls_thr {
            return (false, "class_specific_threshold_failed");
        }
    }
    let cset = conformal_prediction_set(&sig.sorted_known_probs, gate.conformal_q_hat);
    if cset.len() > gate.max_conformal_set_size && sig.prob_margin < 0.12 {
        return (false, "conformal_set_ambiguous");
    }
    (true, "accepted_v3")
}

/// Evaluate whether `sig` passes the layered open-world acceptance gate.
pub fn accept_layered(sig: &OpenWorldSignals, gate: &LayeredGateConfig) -> (bool, &'static str) {
    if gate.use_structural_guard && sig.structural != StructuralStatus::Clear {
        return (false, sig.structural.as_str());
    }
    if sig.p_top_with_bg < gate.min_top_prob_with_bg {
        return (false, "low_prob_with_bg");
    }
    if sig.bg_logit_margin < gate.min_bg_logit_margin {
        return (false, "background_margin_failed");
    }
    if sig.pos_proto_sim < gate.min_pos_proto_sim {
        return (false, "low_prototype_similarity");
    }
    if sig.support_density < gate.min_support_density {
        return (false, "low_support_density");
    }
    if sig.ovr_max_prob < gate.min_ovr_prob {
        return (false, "ovr_detector_rejected");
    }
    (true, "accepted")
}

/// Binary OOD separation metrics (threshold-free AUROC, AUPR, and FPR@95%TPR / FPR@90%TPR).
/// Label `true` = In-Distribution (positive for acceptance), `false` = OOD (negative).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OodSeparationCurve {
    pub auroc: f64,
    pub aupr_ood_as_pos: f64,
    pub fpr_at_95_id_tpr: f64,
    pub fpr_at_90_id_tpr: f64,
    pub threshold_95_tpr: f64,
    pub threshold_90_tpr: f64,
}

/// Higher `score` indicates higher confidence of being In-Distribution.
pub fn evaluate_ood_separation(scores_and_is_id: &[(f64, bool)]) -> OodSeparationCurve {
    let mut sorted = scores_and_is_id.to_vec();
    sorted.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let n_id = sorted.iter().filter(|x| x.1).count();
    let n_ood = sorted.iter().filter(|x| !x.1).count();
    if n_id == 0 || n_ood == 0 {
        return OodSeparationCurve {
            auroc: 0.5,
            aupr_ood_as_pos: 0.5,
            fpr_at_95_id_tpr: 1.0,
            fpr_at_90_id_tpr: 1.0,
            threshold_95_tpr: 0.0,
            threshold_90_tpr: 0.0,
        };
    }

    // AUROC via Mann-Whitney rank statistic.
    let id_scores: Vec<f64> = sorted.iter().filter(|x| x.1).map(|x| x.0).collect();
    let ood_scores: Vec<f64> = sorted.iter().filter(|x| !x.1).map(|x| x.0).collect();
    let mut wins = 0.0;
    for &p in &id_scores {
        for &n in &ood_scores {
            if p > n {
                wins += 1.0;
            } else if (p - n).abs() < 1e-12 {
                wins += 0.5;
            }
        }
    }
    let auroc = wins / (n_id * n_ood) as f64;

    // FPR (fraction of OOD falsely accepted) at 95% and 90% ID recall.
    let threshold_at_tpr = |target_tpr: f64| -> (f64, f64) {
        let idx = (((id_scores.len() as f64) * target_tpr).ceil() as usize)
            .saturating_sub(1)
            .min(id_scores.len() - 1);
        let thr = id_scores[idx];
        let fa = ood_scores.iter().filter(|&&s| s >= thr).count();
        (fa as f64 / n_ood as f64, thr)
    };
    let (fpr_95, thr_95) = threshold_at_tpr(0.95);
    let (fpr_90, thr_90) = threshold_at_tpr(0.90);

    // AUPR treating OOD as positive class (ranked by ascending ID score = descending novelty).
    let mut asc = sorted;
    asc.reverse();
    let mut tp = 0usize;
    let mut prev_rec = 0.0;
    let mut aupr = 0.0;
    for (idx, &(_, is_id)) in asc.iter().enumerate() {
        if !is_id {
            tp += 1;
            let rec = tp as f64 / n_ood as f64;
            let prec = tp as f64 / (idx + 1) as f64;
            aupr += prec * (rec - prev_rec);
            prev_rec = rec;
        }
    }

    OodSeparationCurve {
        auroc,
        aupr_ood_as_pos: aupr,
        fpr_at_95_id_tpr: fpr_95,
        fpr_at_90_id_tpr: fpr_90,
        threshold_95_tpr: thr_95,
        threshold_90_tpr: thr_90,
    }
}

/// Full open-world thresholded performance metrics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenWorldThresholdReport {
    pub name: String,
    pub id_total: usize,
    pub id_accepted: usize,
    pub id_correct: usize,
    pub id_raw_accuracy: f64,
    pub id_selective_accuracy: f64,
    pub id_coverage: f64,
    pub id_frr: f64,
    pub macro_f1: f64,
    pub worst_class_accuracy: f64,
    pub ood_total: usize,
    pub ood_false_accepts: usize,
    pub far: f64,
    pub ood_precision: f64,
    pub ood_recall: f64,
    pub ood_f1: f64,
    pub aurc: f64,
}

pub fn score_open_world_predictions(
    name: &str,
    items: &[(&str, bool, &str, f64, bool)], // (truth_label, is_ood, pred_label, conf, accepted)
) -> OpenWorldThresholdReport {
    let mut id_total = 0usize;
    let mut id_acc = 0usize;
    let mut id_ok = 0usize;
    let mut ood_total = 0usize;
    let mut ood_fa = 0usize;
    let mut ood_tp = 0usize;
    let mut ood_fp = 0usize;
    let mut cm = ConfusionMatrix::default();
    let mut obs = Vec::new();
    let mut per_cls: BTreeMap<String, (usize, usize)> = BTreeMap::new();

    for &(truth, is_ood, pred, conf, accepted) in items {
        if is_ood {
            oos_count(&mut ood_total, &mut ood_fa, &mut ood_tp, accepted);
        } else {
            id_total += 1;
            let entry = per_cls.entry(truth.to_string()).or_insert((0, 0));
            entry.1 += 1;
            if accepted {
                id_acc += 1;
                cm.add(truth, pred);
                let correct = pred == truth;
                if correct {
                    id_ok += 1;
                    entry.0 += 1;
                }
                obs.push(ConfidenceObservation::new(conf, correct));
            } else {
                ood_fp += 1;
            }
        }
    }
    let far = if ood_total == 0 {
        0.0
    } else {
        ood_fa as f64 / ood_total as f64
    };
    let ood_rec = if ood_total == 0 {
        0.0
    } else {
        ood_tp as f64 / ood_total as f64
    };
    let ood_prec = if ood_tp + ood_fp == 0 {
        0.0
    } else {
        ood_tp as f64 / (ood_tp + ood_fp) as f64
    };
    let ood_f1 = if ood_prec + ood_rec == 0.0 {
        0.0
    } else {
        2.0 * ood_prec * ood_rec / (ood_prec + ood_rec)
    };
    let worst_class = per_cls
        .values()
        .filter(|(_, t)| *t > 0)
        .map(|(ok, t)| *ok as f64 / *t as f64)
        .fold(1.0f64, f64::min);
    let rc = risk_coverage(&obs);

    OpenWorldThresholdReport {
        name: name.to_string(),
        id_total,
        id_accepted: id_acc,
        id_correct: id_ok,
        id_raw_accuracy: id_ok as f64 / id_total.max(1) as f64,
        id_selective_accuracy: id_ok as f64 / id_acc.max(1) as f64,
        id_coverage: id_acc as f64 / id_total.max(1) as f64,
        id_frr: (id_total.saturating_sub(id_acc)) as f64 / id_total.max(1) as f64,
        macro_f1: cm.macro_f1().unwrap_or(0.0),
        worst_class_accuracy: if per_cls.is_empty() { 0.0 } else { worst_class },
        ood_total,
        ood_false_accepts: ood_fa,
        far,
        ood_precision: ood_prec,
        ood_recall: ood_rec,
        ood_f1,
        aurc: rc.aurc,
    }
}

fn oos_count(tot: &mut usize, fa: &mut usize, tp: &mut usize, accepted: bool) {
    *tot += 1;
    if accepted {
        *fa += 1;
    } else {
        *tp += 1;
    }
}
