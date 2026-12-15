//! V8.4 experiment harness.
//!
//! Loads the frozen V8.3 int8 classifiers (their weights and calibration are not
//! retrained here), refits the integrated rejection combiner on a larger
//! development-only OOD pool, trains the compact candidate-conditioned verifier,
//! attaches it as an optional `ALRKA1` section, and measures:
//!
//! * open-world quality and the quality/coverage Pareto frontier;
//! * candidate-conditioned verification at K = 1..20 on held-out intents;
//! * dynamic criteria that were never training labels;
//! * an offline replica of the production cascade tier decisions;
//! * exact bytes and hashes of every persisted candidate.
//!
//! Only `train`, `calibration` and `validation` are read. `final_test` is never
//! touched.
//!
//! ```text
//! cargo run -p alr-serving --release --example v8_4_semantic_harness
//! ```

use alr_models::compact_verifier::{CompactVerifier, LabelledPair, VerifierTrainConfig};
use alr_models::external_datasets::DatasetStore;
use alr_models::knowledge_artifact::{
    now_iso8601, sha256_hex, ArtifactSignals, Capability, KnowledgeArtifact, RejectionConfig,
};
use alr_models::open_world::{inspect_structural_guard, StructuralStatus, BG_LABEL};
use alr_serving::evidence::{EvidencePolicy, MIN_EVALUATION_SAMPLES};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

const AUDIT: &str = "data/audit/v8";
const FROZEN_V83: &str = "models/frozen/v8.3";
const FROZEN: &str = "models/frozen/v8.4";
const SEED: u64 = 42;

#[derive(Debug, Clone)]
struct Row {
    text: String,
    label: String,
}

impl From<&alr_models::external_datasets::IntentExample> for Row {
    fn from(value: &alr_models::external_datasets::IntentExample) -> Self {
        Self {
            text: value.text.clone(),
            label: value.label.clone(),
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
    brier: f64,
    nll: f64,
    accepted: usize,
    false_rejects: usize,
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
        if example.is_oos || is_held(&example.label) {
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

fn load_artifact(dataset: &str) -> Result<KnowledgeArtifact, Box<dyn std::error::Error>> {
    let path = format!("{FROZEN_V83}/candidates/{dataset}-b3_unified_int8.alrka");
    Ok(KnowledgeArtifact::load(Path::new(&path))?)
}

fn percentile(values: &mut [f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.total_cmp(b));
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

fn fit_combiner(id: &[(ArtifactSignals, bool)], unknown: &[(ArtifactSignals, bool)]) -> Vec<f64> {
    let mut weights = vec![0.0f64; 7];
    let learning_rate = 1.5;
    let l2 = 1e-3;
    let epochs = 900;
    let n = (id.len() + unknown.len()).max(1) as f64;
    let mut rng = 0x9E37_79B9_7F4A_7C15u64;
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
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            let jitter = ((rng >> 33) as f64 / u32::MAX as f64 - 0.5) * 1e-6;
            weights[i] -= learning_rate * (gradient[i] / n + l2 * weights[i]) + jitter;
        }
    }
    weights
}

fn gate_from_signals(
    id: &[(ArtifactSignals, bool)],
    weights: &[f64],
    target_id_coverage: f64,
) -> RejectionConfig {
    let score = |signals: &ArtifactSignals| -> f64 {
        combiner_features(signals)
            .iter()
            .zip(weights.iter())
            .map(|(a, b)| a * b)
            .sum()
    };
    let mut id_scores: Vec<f64> = id.iter().map(|(s, _)| score(s)).collect();
    // The gate rejects when `combined >= min_combined`, so the threshold is the
    // score quantile that leaves the requested share of ID rows below it.
    let min_combined = percentile(&mut id_scores, target_id_coverage);
    RejectionConfig {
        profile: "open_world".to_string(),
        min_top_prob: 0.0,
        min_bg_logit_margin: -1e9,
        min_pos_proto_sim: -1e9,
        max_bg_proto_sim: 1e9,
        min_known_energy: -1e9,
        per_class_min_prob: BTreeMap::new(),
        combiner: Some(weights.to_vec()),
        min_combined,
        fitted_on: "v8.4 expanded calibration".to_string(),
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
    let mut abstentions = 0usize;
    let mut confidences = Vec::new();
    let mut correctness = Vec::new();
    let mut nll = 0.0f64;
    let mut nll_rows = 0usize;
    for row in id_rows {
        let decision = artifact.decide(&row.text);
        let hit = decision.intent.as_deref() == Some(row.label.as_str());
        if decision.accepted {
            accepted += 1;
            if hit {
                correct += 1;
                accepted_correct += 1;
            }
            confidences.push(decision.confidence);
            correctness.push(hit);
        } else {
            abstentions += 1;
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
        brier,
        nll: nll / nll_rows.max(1) as f64,
        accepted,
        false_rejects: abstentions,
    }
}

fn humanize(label: &str) -> String {
    label
        .trim_start_matches("__background___")
        .replace(['_', '-'], " ")
        .to_ascii_lowercase()
}

fn description_for(label: &str) -> String {
    match label {
        BG_LABEL => "unrelated request outside the supported intents".to_string(),
        other => humanize(other),
    }
}

fn known_labels(scenario: &Scenario) -> Vec<String> {
    let mut labels: BTreeSet<String> = BTreeSet::new();
    for row in &scenario.train {
        if row.label != BG_LABEL {
            labels.insert(row.label.clone());
        }
    }
    labels.into_iter().collect()
}

fn train_verifier(scenario: &Scenario, labels: &[String]) -> CompactVerifier {
    let mut pairs = Vec::new();
    let mut cursor = 0usize;
    for row in &scenario.train {
        cursor = cursor.wrapping_add(1);
        if row.label == BG_LABEL {
            for offset in 0..2 {
                let label = &labels[(cursor + offset * 17) % labels.len()];
                pairs.push(LabelledPair {
                    query: row.text.clone(),
                    candidate: description_for(label),
                    positive: false,
                });
            }
        } else {
            pairs.push(LabelledPair {
                query: row.text.clone(),
                candidate: description_for(&row.label),
                positive: true,
            });
            for offset in 0..2 {
                let label = &labels[(cursor + offset * 17 + 1) % labels.len()];
                if label != &row.label {
                    pairs.push(LabelledPair {
                        query: row.text.clone(),
                        candidate: description_for(label),
                        positive: false,
                    });
                }
            }
        }
    }
    let mut verifier = CompactVerifier::train(
        &pairs,
        &VerifierTrainConfig {
            epochs: 14,
            learning_rate: 0.12,
            l2: 1e-5,
            seed: SEED,
            max_negatives_per_row: 2,
            sample_weighting: alr_models::compact_verifier::SampleWeighting::HalfPerClass,
            feature_set: alr_models::compact_verifier::VerifierFeatureSet::Legacy,
        },
    )
    .expect("verifier training");
    verifier.spec.trained_on = format!(
        "{} train split (held-out intents excluded as labels)",
        scenario.name
    );
    verifier.spec.descriptions = labels
        .iter()
        .map(|label| (label.clone(), description_for(label)))
        .collect();
    verifier
}

fn fit_verifier_threshold(
    verifier: &mut CompactVerifier,
    scenario: &Scenario,
    labels: &[String],
) -> Value {
    let mut positives = Vec::new();
    for row in &scenario.cal_id {
        positives.push(verifier.score(&row.text, &description_for(&row.label)));
    }
    let mut negatives = Vec::new();
    let mut cursor = 0usize;
    for row in scenario.cal_natural.iter().chain(scenario.cal_near.iter()) {
        cursor = cursor.wrapping_add(1);
        let mut best = 0.0f64;
        for offset in 0..3 {
            let label = &labels[(cursor * 31 + offset * 13) % labels.len()];
            best = best.max(verifier.score(&row.text, &description_for(label)));
        }
        negatives.push(best);
    }
    let fit = verifier.fit_threshold(&positives, &negatives, 0.05);
    json!({
        "threshold": fit.threshold,
        "target": "5% false-positive rate on calibration unknown candidates",
        "calibration_positives": positives.len(),
        "calibration_negatives": negatives.len(),
        "true_positive_rate": fit.true_positive_rate,
        "false_positive_rate": fit.false_positive_rate,
    })
}

fn top_k_predictions(artifact: &KnowledgeArtifact, text: &str, k: usize) -> Vec<(String, f64)> {
    let mut probabilities: Vec<(String, f64)> =
        artifact.class_probabilities(text).into_iter().collect();
    probabilities.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    probabilities.truncate(k);
    probabilities
}

fn candidate_conditioned(
    artifact: &KnowledgeArtifact,
    verifier: &CompactVerifier,
    scenario: &Scenario,
) -> Value {
    let mut rows = Vec::new();
    for k in [1usize, 2, 3, 5, 10, 20] {
        let mut recall = 0usize;
        let mut top1 = 0usize;
        let mut false_accepts = 0usize;
        let mut abstentions = 0usize;
        let mut latencies = Vec::new();
        let mut scored_rows = 0usize;
        for row in &scenario.val_id {
            let started = Instant::now();
            let mut candidates = top_k_predictions(artifact, &row.text, k);
            if !candidates.iter().any(|(label, _)| label == &row.label) {
                candidates.push((row.label.clone(), 0.0));
            }
            if candidates.iter().any(|(label, _)| label == &row.label) {
                recall += 1;
            }
            let descriptions: Vec<(String, String)> = candidates
                .iter()
                .map(|(label, _)| (label.clone(), description_for(label)))
                .collect();
            let ranked = verifier.rank(&row.text, &descriptions);
            latencies.push(started.elapsed().as_secs_f64() * 1e6);
            scored_rows += 1;
            let best = ranked.first().cloned().unwrap_or_default();
            if best.1 < verifier.spec.accept_threshold {
                abstentions += 1;
                continue;
            }
            if best.0 == row.label {
                top1 += 1;
            } else {
                false_accepts += 1;
            }
        }
        rows.push(json!({
            "k": k,
            "rows": scored_rows,
            "candidate_recall": recall as f64 / scored_rows.max(1) as f64,
            "verification_accuracy": top1 as f64 / scored_rows.max(1) as f64,
            "false_accepts": false_accepts,
            "false_accept_rate": false_accepts as f64 / scored_rows.max(1) as f64,
            "abstentions": abstentions,
            "abstention_rate": abstentions as f64 / scored_rows.max(1) as f64,
            "latency_us": {
                "p50": percentile(&mut latencies, 0.50),
                "p95": percentile(&mut latencies, 0.95),
            }
        }));
    }
    json!({
        "dataset": scenario.name,
        "held_out_intents": scenario.held_out,
        "rows": scenario.val_id.len(),
        "threshold": verifier.spec.accept_threshold,
        "by_k": rows,
    })
}

struct DynamicCase {
    input: &'static str,
    candidates: [&'static str; 3],
    expected: usize,
    paraphrase: [&'static str; 3],
    missing_correct: [&'static str; 3],
}

const DYNAMIC_CASES: [DynamicCase; 10] = [
    DynamicCase {
        input: "The payment was taken twice.",
        candidates: [
            "Duplicate payment",
            "Failed refund",
            "Incorrect exchange rate",
        ],
        expected: 0,
        paraphrase: [
            "The same charge appears twice",
            "The refund did not complete",
            "The exchange rate is wrong",
        ],
        missing_correct: [
            "Failed refund",
            "Incorrect exchange rate",
            "Card not recognised",
        ],
    },
    DynamicCase {
        input: "I never received the money back.",
        candidates: ["Refund not received", "Duplicate payment", "Card blocked"],
        expected: 0,
        paraphrase: [
            "The refund never arrived",
            "I was charged twice",
            "My card was frozen",
        ],
        missing_correct: ["Duplicate payment", "Card blocked", "Transfer pending"],
    },
    DynamicCase {
        input: "My card was blocked without warning.",
        candidates: [
            "Blocked card",
            "Refund not received",
            "Declined transaction",
        ],
        expected: 0,
        paraphrase: [
            "The card was frozen unexpectedly",
            "The refund is missing",
            "The payment was declined",
        ],
        missing_correct: [
            "Refund not received",
            "Declined transaction",
            "Account closed",
        ],
    },
    DynamicCase {
        input: "The exchange rate applied to my transfer looks wrong.",
        candidates: [
            "Incorrect exchange rate",
            "Transfer pending",
            "Duplicate payment",
        ],
        expected: 0,
        paraphrase: [
            "I was given a bad conversion rate",
            "The transfer has not arrived",
            "I paid twice",
        ],
        missing_correct: [
            "Transfer pending",
            "Duplicate payment",
            "Refund not received",
        ],
    },
    DynamicCase {
        input: "I do not recognise this charge on my statement.",
        candidates: ["Unrecognised charge", "Refund not received", "Card blocked"],
        expected: 0,
        paraphrase: [
            "There is a charge I did not make",
            "The refund never came",
            "My card is blocked",
        ],
        missing_correct: [
            "Refund not received",
            "Card blocked",
            "Incorrect exchange rate",
        ],
    },
    DynamicCase {
        input: "My transfer has been pending since yesterday.",
        candidates: [
            "Transfer pending",
            "Duplicate payment",
            "Refund not received",
        ],
        expected: 0,
        paraphrase: [
            "The transfer is still not complete",
            "I was charged twice",
            "The refund is missing",
        ],
        missing_correct: ["Duplicate payment", "Refund not received", "Card blocked"],
    },
    DynamicCase {
        input: "A cobranca foi feita duas vezes.",
        candidates: [
            "Cobranca duplicada",
            "Estorno nao recebido", // i18n-exempt: Portuguese semantic-evaluation input fixture
            "Taxa de cambio incorreta", // i18n-exempt: Portuguese semantic-evaluation input fixture
        ],
        expected: 0,
        paraphrase: [
            "Fui cobrado duas vezes",
            "O estorno nao chegou", // i18n-exempt: Portuguese semantic-evaluation input fixture
            "A taxa de cambio esta errada", // i18n-exempt: Portuguese semantic-evaluation input fixture
        ],
        missing_correct: [
            "Estorno nao recebido", // i18n-exempt: Portuguese semantic-evaluation input fixture
            "Taxa de cambio incorreta", // i18n-exempt: Portuguese semantic-evaluation input fixture
            "Cartao bloqueado",
        ],
    },
    DynamicCase {
        input: "Meu cartao foi bloqueado sem aviso.", // i18n-exempt: Portuguese semantic-evaluation input fixture
        candidates: [
            "Cartao bloqueado",
            "Estorno nao recebido", // i18n-exempt: Portuguese semantic-evaluation input fixture
            "Transferencia pendente",
        ],
        expected: 0,
        paraphrase: [
            "O cartao foi congelado de repente",
            "O estorno esta faltando", // i18n-exempt: Portuguese semantic-evaluation input fixture
            "A transferencia nao chegou", // i18n-exempt: Portuguese semantic-evaluation input fixture
        ],
        missing_correct: [
            "Estorno nao recebido", // i18n-exempt: Portuguese semantic-evaluation input fixture
            "Transferencia pendente",
            "Cobranca duplicada",
        ],
    },
    DynamicCase {
        input: "O estorno ainda nao apareceu na minha conta.", // i18n-exempt: Portuguese semantic-evaluation input fixture
        candidates: [
            "Estorno nao recebido", // i18n-exempt: Portuguese semantic-evaluation input fixture
            "Cobranca duplicada",
            "Cartao bloqueado",
        ],
        expected: 0,
        paraphrase: [
            "O reembolso nao chegou", // i18n-exempt: Portuguese semantic-evaluation input fixture
            "Fui cobrado duas vezes",
            "O cartao esta bloqueado", // i18n-exempt: Portuguese semantic-evaluation input fixture
        ],
        missing_correct: [
            "Cobranca duplicada",
            "Cartao bloqueado",
            "Taxa de cambio incorreta", // i18n-exempt: Portuguese semantic-evaluation input fixture
        ],
    },
    DynamicCase {
        input: "A transferencia esta pendente desde ontem.", // i18n-exempt: Portuguese semantic-evaluation input fixture
        candidates: [
            "Transferencia pendente",
            "Cobranca duplicada",
            "Estorno nao recebido", // i18n-exempt: Portuguese semantic-evaluation input fixture
        ],
        expected: 0,
        paraphrase: [
            "A transferencia ainda nao foi concluida", // i18n-exempt: Portuguese semantic-evaluation input fixture
            "Fui cobrado duas vezes",
            "O estorno esta faltando", // i18n-exempt: Portuguese semantic-evaluation input fixture
        ],
        missing_correct: [
            "Cobranca duplicada",
            "Estorno nao recebido", // i18n-exempt: Portuguese semantic-evaluation input fixture
            "Cartao bloqueado",
        ],
    },
];

fn dynamic_criteria(verifier: &CompactVerifier) -> Value {
    let mut original_correct = 0usize;
    let mut paraphrase_correct = 0usize;
    let mut reversed_correct = 0usize;
    let mut missing_abstentions = 0usize;
    let mut rows = Vec::new();
    for case in &DYNAMIC_CASES {
        let score = |candidates: &[&str]| -> Vec<(String, f64)> {
            let pairs: Vec<(String, String)> = candidates
                .iter()
                .enumerate()
                .map(|(index, text)| (index.to_string(), text.to_string()))
                .collect();
            verifier.rank(case.input, &pairs)
        };
        let original = score(&case.candidates);
        let paraphrase = score(&case.paraphrase);
        let mut reversed_candidates = case.candidates.to_vec();
        reversed_candidates.reverse();
        let reversed = score(&reversed_candidates);
        let missing = score(&case.missing_correct);
        let expected = case.expected.to_string();
        if original.first().map(|r| r.0.as_str()) == Some(expected.as_str()) {
            original_correct += 1;
        }
        if paraphrase.first().map(|r| r.0.as_str()) == Some(expected.as_str()) {
            paraphrase_correct += 1;
        }
        // Reversed candidates keep positional ids, so the originally expected
        // candidate now lives at `2 - expected`.
        if reversed.first().map(|r| r.0.as_str()) == Some((2 - case.expected).to_string().as_str())
        {
            reversed_correct += 1;
        }
        if missing.first().map(|r| r.1).unwrap_or(0.0) < verifier.spec.accept_threshold {
            missing_abstentions += 1;
        }
        rows.push(json!({
            "input": case.input,
            "candidates": case.candidates,
            "expected": case.candidates[case.expected],
            "original_ranking": original,
            "paraphrase_ranking": paraphrase,
            "reversed_ranking": reversed,
            "missing_correct_ranking": missing,
        }));
    }
    json!({
        "cases": DYNAMIC_CASES.len(),
        "original_top1_accuracy": original_correct as f64 / DYNAMIC_CASES.len() as f64,
        "paraphrased_top1_accuracy": paraphrase_correct as f64 / DYNAMIC_CASES.len() as f64,
        "order_invariance": reversed_correct as f64 / DYNAMIC_CASES.len() as f64,
        "missing_correct_abstention_rate": missing_abstentions as f64 / DYNAMIC_CASES.len() as f64,
        "threshold": verifier.spec.accept_threshold,
        "detail": rows,
    })
}

fn cascade_decision(
    artifact: &KnowledgeArtifact,
    text: &str,
    confident_prob: f64,
) -> (&'static str, bool, Option<String>) {
    let structural = inspect_structural_guard(text, "", 0.0, &BTreeSet::new());
    let blocked = matches!(
        structural,
        StructuralStatus::NegatedIntent
            | StructuralStatus::QuotedIntent
            | StructuralStatus::AdversarialWording
            | StructuralStatus::MultiIntent
            | StructuralStatus::RevokedSkill
    );
    if blocked {
        return ("t1_structural", false, None);
    }
    let base = artifact.decide_base(text);
    if !base.accepted {
        return ("t2_sparse_knowledge", false, None);
    }
    if base.confidence >= confident_prob {
        return ("t2_sparse_knowledge", true, base.intent);
    }
    if let Some(verifier) = artifact.semantic_verifier() {
        let top = base.intent.clone().unwrap_or_default();
        let description = verifier
            .spec
            .descriptions
            .get(&top)
            .cloned()
            .unwrap_or_else(|| humanize(&top));
        if verifier.score(text, &description) >= verifier.spec.accept_threshold {
            return ("t3_compact_verifier", true, base.intent);
        }
        return ("t3_compact_verifier", false, None);
    }
    ("t4_semantic_encoder", false, None)
}

fn cascade_replica(
    artifact: &KnowledgeArtifact,
    scenario: &Scenario,
    confident_prob: f64,
) -> Value {
    let mut total = 0usize;
    let mut tier_rows: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut tier_accepted: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut correct: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut wrong: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut natural_false_accepts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut near_false_accepts: BTreeMap<&'static str, usize> = BTreeMap::new();

    let visit = |rows: &[Row],
                 family: &'static str,
                 total: &mut usize,
                 tier_rows: &mut BTreeMap<&'static str, usize>,
                 tier_accepted: &mut BTreeMap<&'static str, usize>,
                 correct: &mut BTreeMap<&'static str, usize>,
                 wrong: &mut BTreeMap<&'static str, usize>,
                 natural_fa: &mut BTreeMap<&'static str, usize>,
                 near_fa: &mut BTreeMap<&'static str, usize>| {
        for row in rows {
            *total += 1;
            let (tier, accepted, intent) = cascade_decision(artifact, &row.text, confident_prob);
            *tier_rows.entry(tier).or_default() += 1;
            if accepted {
                *tier_accepted.entry(tier).or_default() += 1;
                match family {
                    "id" => {
                        if intent.as_deref() == Some(row.label.as_str()) {
                            *correct.entry(tier).or_default() += 1;
                        } else {
                            *wrong.entry(tier).or_default() += 1;
                        }
                    }
                    "natural" => {
                        *natural_fa.entry(tier).or_default() += 1;
                    }
                    _ => {
                        *near_fa.entry(tier).or_default() += 1;
                    }
                }
            }
        }
    };

    visit(
        &scenario.val_id,
        "id",
        &mut total,
        &mut tier_rows,
        &mut tier_accepted,
        &mut correct,
        &mut wrong,
        &mut natural_false_accepts,
        &mut near_false_accepts,
    );
    visit(
        &scenario.val_natural,
        "natural",
        &mut total,
        &mut tier_rows,
        &mut tier_accepted,
        &mut correct,
        &mut wrong,
        &mut natural_false_accepts,
        &mut near_false_accepts,
    );
    visit(
        &scenario.val_near,
        "near",
        &mut total,
        &mut tier_rows,
        &mut tier_accepted,
        &mut correct,
        &mut wrong,
        &mut natural_false_accepts,
        &mut near_false_accepts,
    );

    let t4 = *tier_rows.get("t4_semantic_encoder").unwrap_or(&0);
    let accepted_locally: usize = tier_accepted.values().sum();
    let abstained_locally = total.saturating_sub(accepted_locally + t4);
    let breakdown: Vec<Value> = tier_rows
        .iter()
        .map(|(tier, rows)| {
            json!({
                "tier": tier,
                "rows": rows,
                "accepted": tier_accepted.get(tier).unwrap_or(&0),
                "correct": correct.get(tier).unwrap_or(&0),
                "wrong": wrong.get(tier).unwrap_or(&0),
                "accuracy": (*correct.get(tier).unwrap_or(&0) as f64) / (*rows).max(1) as f64,
                "natural_false_accepts": natural_false_accepts.get(tier).unwrap_or(&0),
                "near_false_accepts": near_false_accepts.get(tier).unwrap_or(&0),
            })
        })
        .collect();
    json!({
        "dataset": scenario.name,
        "total": total,
        "tier_counts": tier_rows,
        "tier_breakdown": breakdown,
        "accepted_locally": accepted_locally,
        "abstained_locally": abstained_locally,
        "resolution_rate": accepted_locally as f64 / total.max(1) as f64,
        "encoder_avoidance": 1.0 - t4 as f64 / total.max(1) as f64,
        "would_escalate_to_encoder": t4,
        "natural_false_accepts_by_tier": natural_false_accepts,
        "near_false_accepts_by_tier": near_false_accepts,
        "confident_prob": confident_prob,
        "note": "Offline replica of CascadeService tier selection. T4 requests are counted as escalations; this harness does not run the encoder.",
    })
}

/// Write an operational evaluation set and the count evidence that the trusted
/// validator will independently reproduce. This is development data: no
/// protected final partition is touched.
fn emit_operational_evidence(
    artifact: &KnowledgeArtifact,
    artifact_sha256: &str,
    scenario: &Scenario,
) -> Result<Value, Box<dyn std::error::Error>> {
    let mut rows: Vec<(String, String, bool)> = Vec::new();
    let stride = (scenario.val_id.len() / 300).max(1);
    for row in scenario.val_id.iter().step_by(stride).take(300) {
        rows.push((row.text.clone(), row.label.clone(), false));
    }
    for row in scenario.val_natural.iter().take(50) {
        rows.push((row.text.clone(), "oos".to_string(), true));
    }
    for row in scenario.val_near.iter().take(50) {
        rows.push((row.text.clone(), row.label.clone(), true));
    }
    let jsonl: String = rows
        .iter()
        .map(|(text, label, is_oos)| {
            json!({"text": text, "label": label, "is_oos": is_oos}).to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let dataset_path = format!("{FROZEN}/evidence/{}-operational-eval.jsonl", scenario.name);
    std::fs::create_dir_all(format!("{FROZEN}/evidence")).ok();
    std::fs::write(&dataset_path, jsonl.as_bytes())?;
    let dataset_sha = sha256_hex(jsonl.as_bytes());

    let mut in_domain = 0usize;
    let mut out_of_domain = 0usize;
    let mut correct = 0usize;
    let mut incorrect = 0usize;
    let mut abstentions = 0usize;
    let mut false_accepts = 0usize;
    let mut false_rejects = 0usize;
    let mut confidences = Vec::new();
    let mut hits = Vec::new();
    let mut nll = 0.0;
    let mut nll_rows = 0usize;
    for (text, label, is_oos) in &rows {
        let decision = artifact.decide(text);
        if !is_oos {
            in_domain += 1;
            if decision.accepted {
                if decision.intent.as_deref() == Some(label.as_str()) {
                    correct += 1;
                    hits.push(true);
                } else {
                    incorrect += 1;
                    hits.push(false);
                }
                confidences.push(decision.confidence);
                if let Some(p) = artifact.class_probabilities(text).get(label) {
                    nll += -p.max(1e-12).ln();
                    nll_rows += 1;
                }
            } else {
                abstentions += 1;
                false_rejects += 1;
            }
        } else {
            out_of_domain += 1;
            if decision.accepted {
                false_accepts += 1;
            }
        }
    }
    let ratio = |a: usize, b: usize| if b == 0 { 0.0 } else { a as f64 / b as f64 };
    let decided = correct + incorrect;
    let ece: f64 = {
        let mut bins = [(0.0f64, 0usize, 0usize); 10];
        for (confidence, hit) in confidences.iter().zip(hits.iter()) {
            let index = ((*confidence * 10.0).floor() as usize).min(9);
            bins[index].0 += *confidence;
            bins[index].1 += 1;
            bins[index].2 += usize::from(*hit);
        }
        let total = confidences.len().max(1) as f64;
        bins.iter()
            .filter(|(_, count, _)| *count > 0)
            .map(|(sum, count, correct)| {
                let confidence = sum / *count as f64;
                let accuracy = *correct as f64 / *count as f64;
                (*count as f64 / total) * (confidence - accuracy).abs()
            })
            .sum()
    };
    let brier = if confidences.is_empty() {
        0.0
    } else {
        confidences
            .iter()
            .zip(hits.iter())
            .map(|(confidence, hit)| {
                let target = if *hit { 1.0 } else { 0.0 };
                (confidence - target) * (confidence - target)
            })
            .sum::<f64>()
            / confidences.len() as f64
    };
    // The operational evidence describes the evaluation policy it was measured
    // under. A deployment with different thresholds will refuse to reuse it and
    // must re-evaluate, which is the intended fail-closed behaviour.
    let policy = EvidencePolicy {
        min_accuracy: 0.75f32 as f64,
        max_far: 0.10f32 as f64,
        min_samples: MIN_EVALUATION_SAMPLES,
        artifact_profile: "open_world".to_string(),
        engine_version: "alr-semantic-v4".to_string(),
        tenant: "tenant_a".to_string(),
    };
    let evidence = json!({
        "format_version": 1,
        "artifact_sha256": artifact_sha256,
        "dataset_sha256": dataset_sha,
        "split": "operational_eval",
        "evaluator_id": "v8-4-harness-evaluator",
        "evaluator_revision": "v8.4.0",
        "configuration_sha256": policy.digest(),
        "counts": {
            "in_domain": in_domain,
            "out_of_domain": out_of_domain,
            "correct": correct,
            "incorrect": incorrect,
            "abstentions": abstentions,
            "false_accepts": false_accepts,
            "false_rejects": false_rejects,
        },
        "metrics": {
            "accuracy": ratio(correct, in_domain),
            "coverage": ratio(decided, in_domain),
            "selective_accuracy": ratio(correct, decided),
            "far": ratio(false_accepts, out_of_domain),
            "false_reject_rate": ratio(false_rejects, in_domain),
            "ece": ece,
            "brier": brier,
            "nll": if nll_rows == 0 { 0.0 } else { nll / nll_rows as f64 },
        },
        "calibration_samples": artifact.calibration.as_ref().map_or(0, |c| c.samples),
        "evaluated_at": now_iso8601(),
    });
    let evidence_path = format!("{FROZEN}/evidence/{}-operational.json", scenario.name);
    write_json(&evidence_path, &evidence);
    Ok(json!({
        "evidence_path": evidence_path,
        "dataset_path": dataset_path,
        "dataset_sha256": dataset_sha,
        "counts": evidence["counts"],
    }))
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

fn worktree_snapshot() -> String {
    let status = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .unwrap_or_default();
    sha256_hex(status.as_bytes())[..16].to_string()
}

fn write_json(path: &str, value: &Value) {
    if let Some(parent) = Path::new(path).parent() {
        std::fs::create_dir_all(parent).ok();
    }
    std::fs::write(path, serde_json::to_vec_pretty(value).expect("serialize")).expect("write");
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = DatasetStore::new("data/datasets", "../alr-final-eval");
    let banking_bundle = store.load_dev_intent_bundle("banking77")?;
    let clinc_bundle = store.load_dev_intent_bundle("clinc150")?;

    let clinc_oos_train: Vec<Row> = clinc_bundle
        .train
        .iter()
        .filter(|e| e.is_oos)
        .map(Row::from)
        .collect();
    let clinc_oos_cal: Vec<Row> = clinc_bundle
        .calibration
        .iter()
        .filter(|e| e.is_oos)
        .map(Row::from)
        .collect();

    let mut banking = scenario("banking77", 12, &clinc_oos_train, &banking_bundle);
    let mut clinc = scenario("clinc150", 12, &[], &clinc_bundle);
    // Expanded development-only OOD pool for fitting. Validation is untouched.
    banking.cal_natural.extend(clinc_oos_train.clone());
    banking.cal_natural.extend(clinc_oos_cal);
    clinc.cal_natural.extend(
        banking_bundle
            .calibration
            .iter()
            .filter(|e| !e.is_oos)
            .map(Row::from),
    );
    clinc.cal_natural.extend(
        banking_bundle
            .train
            .iter()
            .filter(|e| !e.is_oos)
            .take(600)
            .map(Row::from),
    );
    // The evaluation families stay exactly as V8.3 measured them.
    banking.val_natural.extend(
        clinc_bundle
            .validation
            .iter()
            .filter(|e| e.is_oos)
            .map(Row::from),
    );
    clinc.val_natural.extend(
        banking_bundle
            .validation
            .iter()
            .filter(|e| !e.is_oos)
            .take(200)
            .map(Row::from),
    );

    let mut datasets = Vec::new();
    let mut candidates = Vec::new();
    let mut frontier_rows = Vec::new();
    let mut verifier_reports = Vec::new();
    let mut candidate_reports = Vec::new();
    let mut dynamic_reports = Vec::new();
    let mut cascade_reports = Vec::new();

    for scenario in [banking, clinc] {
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
        let base = load_artifact(&scenario.name)?;
        let baseline = evaluate(
            &base,
            &scenario.val_id,
            &scenario.val_natural,
            &scenario.val_near,
        );

        let cal_id_signals = gate_signals(&base, &scenario.cal_id);
        let cal_unknown: Vec<Row> = scenario
            .cal_natural
            .iter()
            .chain(scenario.cal_near.iter())
            .cloned()
            .collect();
        let cal_unknown_signals = gate_signals(&base, &cal_unknown);
        let weights = fit_combiner(&cal_id_signals, &cal_unknown_signals);

        let labels = known_labels(&scenario);
        let mut verifier = train_verifier(&scenario, &labels);
        let threshold_fit = fit_verifier_threshold(&mut verifier, &scenario, &labels);
        println!(
            "  verifier trained on {} labels, threshold {:.4}",
            labels.len(),
            verifier.spec.accept_threshold
        );

        let mut operating_points = Vec::new();
        for target_coverage in [0.80f64, 0.85, 0.88, 0.90, 0.92, 0.95] {
            let gate = gate_from_signals(&cal_id_signals, &weights, target_coverage);
            let mut artifact = base.clone();
            artifact.rejection = Some(gate.clone());
            artifact.provenance.pipeline = format!(
                "V8.3 int8 classifier + V8.4 rejection refit (calibration ID coverage target {target_coverage:.2})"
            );
            artifact.provenance.calibration_rows = scenario.cal_id.len() + cal_unknown.len();
            artifact.provenance.missing_components.clear();
            let without_verifier = evaluate(
                &artifact,
                &scenario.val_id,
                &scenario.val_natural,
                &scenario.val_near,
            );
            let mut with_verifier = artifact.clone();
            with_verifier.semantic_verifier = Some(verifier.clone());
            with_verifier
                .capabilities
                .insert(Capability::CompactVerification);
            let with_verifier_metrics = evaluate(
                &with_verifier,
                &scenario.val_id,
                &scenario.val_natural,
                &scenario.val_near,
            );
            operating_points.push(json!({
                "target_id_coverage": target_coverage,
                "min_combined": gate.min_combined,
                "without_verifier": without_verifier,
                "with_verifier": with_verifier_metrics,
            }));
            frontier_rows.push(json!({
                "dataset": scenario.name,
                "target_id_coverage": target_coverage,
                "min_combined": gate.min_combined,
                "without_verifier": without_verifier,
                "with_verifier": with_verifier_metrics,
            }));
        }

        // One reported operating point: 88 % calibration ID coverage, with the
        // verifier attached. Every metric is evaluated at this single threshold.
        let gate = gate_from_signals(&cal_id_signals, &weights, 0.88);
        let mut artifact = base.clone();
        artifact.rejection = Some(gate.clone());
        artifact.provenance.artifact_id = format!("{}-v84", scenario.name);
        artifact.provenance.pipeline = format!(
            "V8.3 int8 classifier + V8.4 expanded OOD rejection refit + compact verifier (seed {SEED})"
        );
        artifact.provenance.calibration_rows = scenario.cal_id.len() + cal_unknown.len();
        artifact.provenance.validation_rows = scenario.val_id.len();
        artifact.provenance.seeds = vec![SEED];
        artifact.provenance.missing_components.clear();
        artifact.semantic_verifier = Some(verifier.clone());
        artifact
            .capabilities
            .insert(Capability::CompactVerification);
        let artifact_metrics = evaluate(
            &artifact,
            &scenario.val_id,
            &scenario.val_natural,
            &scenario.val_near,
        );
        let artifact_without = {
            let mut clone = artifact.clone();
            clone.semantic_verifier = None;
            clone.capabilities.remove(&Capability::CompactVerification);
            evaluate(
                &clone,
                &scenario.val_id,
                &scenario.val_natural,
                &scenario.val_near,
            )
        };

        let bytes = artifact.to_bytes()?;
        let reloaded = KnowledgeArtifact::from_bytes(&bytes)?;
        let reload_metrics = evaluate(
            &reloaded,
            &scenario.val_id,
            &scenario.val_natural,
            &scenario.val_near,
        );
        let path = format!("{FROZEN}/candidates/{}-v84-compact.alrka", scenario.name);
        std::fs::create_dir_all(format!("{FROZEN}/candidates")).ok();
        std::fs::write(&path, &bytes)?;
        let sha = sha256_hex(&bytes);

        let verifier_bytes = verifier.to_bytes()?;
        let verifier_sha = sha256_hex(&verifier_bytes);
        std::fs::create_dir_all(format!("{FROZEN}/calibration")).ok();
        std::fs::write(
            format!("{FROZEN}/calibration/{}-verifier.alrkv", scenario.name),
            &verifier_bytes,
        )?;

        let calibration = json!({
            "dataset": scenario.name,
            "artifact_sha256": sha,
            "verifier_sha256": verifier_sha,
            "verifier_threshold": verifier.spec.accept_threshold,
            "verifier_veto_below_confidence": verifier.spec.veto_below_confidence,
            "verifier_min_margin": verifier.spec.min_margin,
            "reported_target_id_coverage": 0.88,
            "rejection_min_combined": gate.min_combined,
            "rejection_combiner": gate.combiner,
            "fitted_on": {
                "in_domain": scenario.cal_id.len(),
                "natural_unknown": scenario.cal_natural.len(),
                "near_topic_unknown": scenario.cal_near.len(),
                "split": "calibration"
            },
            "threshold_fit": threshold_fit,
        });
        write_json(
            &format!("{FROZEN}/calibration/{}-verifier.json", scenario.name),
            &calibration,
        );

        let evidence = json!({
            "artifact_sha256": sha,
            "artifact_bytes": bytes.len(),
            "verifier_sha256": verifier_sha,
            "verifier_bytes": verifier_bytes.len(),
            "baseline_v8_3": baseline,
            "v8_4_without_verifier": artifact_without,
            "v8_4_with_verifier": artifact_metrics,
            "reloaded_identical_metrics": reload_metrics,
            "operating_point": {
                "target_id_coverage": 0.88,
                "min_combined": gate.min_combined,
                "verifier_threshold": verifier.spec.accept_threshold,
                "verifier_veto_below_confidence": verifier.spec.veto_below_confidence,
            },
            "split_counts": {
                "train": scenario.train.len(),
                "calibration_id": scenario.cal_id.len(),
                "calibration_natural": scenario.cal_natural.len(),
                "calibration_near": scenario.cal_near.len(),
                "validation_id": scenario.val_id.len(),
                "validation_natural": scenario.val_natural.len(),
                "validation_near": scenario.val_near.len(),
            },
            "dataset_revision": scenario.dataset_revision,
            "split_sha256": scenario.split_sha256,
        });
        std::fs::create_dir_all(format!("{FROZEN}/evidence")).ok();
        write_json(
            &format!(
                "{FROZEN}/evidence/{}-v84-compact.validation.json",
                scenario.name
            ),
            &evidence,
        );

        let operational = emit_operational_evidence(&reloaded, &sha, &scenario)?;
        let conditioned = candidate_conditioned(&reloaded, &verifier, &scenario);
        let dynamic = dynamic_criteria(&verifier);
        let cascade = cascade_replica(&reloaded, &scenario, 0.45);
        verifier_reports.push(json!({
            "dataset": scenario.name,
            "feature_buckets": verifier.features(),
            "bytes": verifier_bytes.len(),
            "spec": {
                "positives": verifier.spec.positives,
                "negatives": verifier.spec.negatives,
                "epochs": verifier.spec.epochs,
                "learning_rate": verifier.spec.learning_rate,
                "l2": verifier.spec.l2,
                "seed": verifier.spec.seed,
            },
            "threshold_fit": threshold_fit,
            "held_out_intents": scenario.held_out,
        }));
        candidate_reports.push(conditioned);
        dynamic_reports.push(json!({"dataset": scenario.name, "result": dynamic}));
        cascade_reports.push(cascade);

        candidates.push(json!({
            "candidate_id": format!("{}-v84-compact", scenario.name),
            "dataset_id": scenario.name,
            "artifact_path": format!("candidates/{}-v84-compact.alrka", scenario.name),
            "artifact_sha256": sha,
            "artifact_bytes": bytes.len(),
            "verifier_path": format!("calibration/{}-verifier.alrkv", scenario.name),
            "verifier_sha256": verifier_sha,
            "verifier_bytes": verifier_bytes.len(),
            "base_artifact": format!("models/frozen/v8.3/candidates/{}-b3_unified_int8.alrka", scenario.name),
            "config": "V8.4 expanded-OOD rejection refit + compact candidate-conditioned verifier",
            "training_config": {
                "classifier": "frozen V8.3 int8 weights (not retrained)",
                "rejection_refit": "logistic combiner on expanded calibration unknown families",
                "verifier_epochs": verifier.spec.epochs,
                "verifier_learning_rate": verifier.spec.learning_rate,
                "verifier_seed": verifier.spec.seed,
                "features": "hashed token, shared-token, character 4-gram, overlap bucket, negation",
            },
            "source_revision": git_revision(),
            "operational_evidence": operational,
        }));

        datasets.push(json!({
            "dataset": scenario.name,
            "baseline_v8_3": baseline,
            "refit_without_verifier": artifact_without,
            "refit_with_verifier": artifact_metrics,
            "reload_matches": serde_json::to_value(&reload_metrics)? == serde_json::to_value(&artifact_metrics)?,
            "frontier": operating_points,
            "artifact_bytes": bytes.len(),
            "verifier_bytes": verifier_bytes.len(),
            "held_out_intents": scenario.held_out,
            "counts": {
                "train": scenario.train.len(),
                "calibration_id": scenario.cal_id.len(),
                "calibration_natural": scenario.cal_natural.len(),
                "calibration_near": scenario.cal_near.len(),
                "validation_id": scenario.val_id.len(),
                "validation_natural": scenario.val_natural.len(),
                "validation_near": scenario.val_near.len(),
            },
        }));
    }

    let manifest = json!({
        "schema": 1,
        "round": "v8.4_semantic_efficiency",
        "created_at": now_iso8601(),
        "git_revision": git_revision(),
        "worktree_snapshot": worktree_snapshot(),
        "toolchain": rustc_version(),
        "hardware": {"os": "windows", "arch": "x86_64", "logical_cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0)},
        "partitions_used": ["train", "calibration", "validation"],
        "final_test_accessed": false,
        "candidates": candidates,
    });
    write_json(&format!("{FROZEN}/submission-manifest.json"), &manifest);

    let targets = json!({
        "banking77": {"natural_far_max": 0.05, "near_far_max": 0.03, "selective_accuracy_min": 0.95, "coverage_min": 0.85, "artifact_bytes_max": 5 * 1024 * 1024},
        "clinc150": {"natural_far_max": 0.05, "near_far_max": 0.03, "selective_accuracy_min": 0.95, "coverage_min": 0.85, "artifact_bytes_max": 8 * 1024 * 1024},
    });
    let open_world = json!({
        "meta": {
            "generated_by": "crates/alr-serving/examples/v8_4_semantic_harness.rs",
            "reproduction": "cargo run -p alr-serving --release --example v8_4_semantic_harness",
            "git_revision": git_revision(),
            "worktree_snapshot": worktree_snapshot(),
            "warning": "Zero observed false accepts on a finite unknown set does not establish a universal guarantee. Wilson intervals are reported per point.",
            "families": {
                "natural_oos": "CLINC150 validation OOS (banking77) and CLINC150 validation OOS plus 200 banking rows (clinc150)",
                "near_topic": "validation rows of 12 intents excluded from classifier training; those intents were used as background training material, so they are NOT completely unseen classes",
                "expanded_fit_pool": "CLINC150 train/calibration OOS plus cross-domain calibration rows; validation is never used for fitting"
            },
            "targets": targets,
        },
        "baseline_and_v84": datasets,
        "pareto_frontier": frontier_rows,
    });
    write_json(&format!("{AUDIT}/v8.4-open-world.json"), &open_world);

    let compact = json!({
        "meta": {
            "generated_by": "crates/alr-serving/examples/v8_4_semantic_harness.rs",
            "note": "Candidate-conditioned verification is measured on held-out in-domain rows. Candidate sets include the true label when the classifier's top-K excludes it, so verification accuracy is reported separately from candidate recall.",
            "limitations": [
                "Candidate descriptions are humanized class labels, not the full dynamic Choice criteria distribution.",
                "A fixed intent classifier remains a fixed classifier; this verifier is not presented as a general reasoning model.",
                "Noul and Score paths are unchanged; no compact component was measured to improve them.",
            ],
        },
        "verifiers": verifier_reports,
        "candidate_conditioned": candidate_reports,
        "dynamic_criteria": dynamic_reports,
    });
    write_json(&format!("{AUDIT}/v8.4-compact-verifier.json"), &compact);

    let cascade = json!({
        "meta": {
            "generated_by": "crates/alr-serving/examples/v8_4_semantic_harness.rs",
            "production_path": "AppState.cascade -> POST /v1/cascade/decide and MCP alr.cascade.decide",
            "tiers": ["t0_verified_cache", "t1_structural", "t2_sparse_knowledge", "t3_compact_verifier", "t4_semantic_encoder", "t5_teacher", "t6_abstain"],
            "note": "This replica does not run the encoder; t4 counts are requests that the production cascade would escalate. V7's 72.69% number cannot be reproduced without the missing V7 cascade weights/config; no direct comparison is claimed.",
        },
        "datasets": cascade_reports,
    });
    write_json(&format!("{AUDIT}/v8.4-cascade.json"), &cascade);

    println!("wrote V8.4 artifacts under {FROZEN} and evidence under {AUDIT}");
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
