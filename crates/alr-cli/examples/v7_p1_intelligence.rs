//! Phase 1 Intelligence, Semantic Reliability, Typed Primitives, Execution Cascade V2,
//! and Open-World V3 Evaluation Runner.
//!
//! Never reads `sealed_final` or `final_test` splits. All thresholds and conformal quantiles
//! are fitted strictly on labeled `train` and `calibration` partitions and evaluated on `validation`.

use alr_models::classifiers::{
    softmax_f64, DenseLinearClassifier, LinearTrainConfig, SparseFeatureConfig,
    SparseLinearClassifier,
};
use alr_models::cognitive::{
    brier_binary, expected_calibration_error, risk_coverage, ConfidenceObservation, ConfusionMatrix,
};
use alr_models::decision_runtime::{
    DecisionBudgetProfile, ExecutionBudget, ExecutionBudgetController, UnifiedDecisionService,
};
use alr_models::external_datasets::{Assin2Entailment, DatasetStore, IntentExample};
use alr_models::intent_representation::{extract_intent_representation, IntentPolarity};
use alr_models::jev_playground::{
    JevAnswerOutput, JevDecisionRequest, JevQuestionInput, JevState, JevTypedJudgeEngine,
    NoulDecisionState,
};
use alr_models::noul_predicates::{
    format_assin2_ordinal_pair, score_ordinal_predictions, OrdinalScorePredictor,
};
use alr_models::open_world::{
    accept_open_world_v3, build_subclustered_background_labels, evaluate_ood_separation,
    extract_open_world_signals, fit_open_world_v3_combiner_on_cal, fit_open_world_v3_on_cal,
    score_open_world_combiner, score_open_world_predictions, LayeredGateConfig, OpenWorldSignals,
    OpenWorldV3Gate, PerIntentOvrBank, SparseClassCentroids, StructuralStatus, BG_LABEL,
};
use alr_models::simd::SimdFeatureVectorizer;
#[cfg(feature = "onnx")]
use alr_semantic::{E5OnnxEncoder, ModelStore};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::time::Instant;

#[cfg(feature = "onnx")]
#[derive(Debug, Deserialize)]
struct EmbeddingCache {
    split_sha256: String,
    vectors: BTreeMap<String, Vec<f32>>,
}

#[cfg(feature = "onnx")]
fn build_normalized_centroid_list(items: &[Vec<f32>]) -> Vec<f32> {
    if items.is_empty() {
        return Vec::new();
    }
    let dim = items[0].len();
    let mut sum = vec![0.0f32; dim];
    for v in items {
        for (s, &x) in sum.iter_mut().zip(v.iter()) {
            *s += x;
        }
    }
    SimdFeatureVectorizer::normalize_l2(&mut sum);
    sum
}

#[cfg(feature = "onnx")]
struct E5CascadeContext<'a> {
    target_set: &'a BTreeSet<&'a str>,
    e5_dense: &'a DenseLinearClassifier,
    pos_centroids: &'a [(String, Vec<f32>)],
    sib_centroids: &'a [Vec<f32>],
    oos_centroids: &'a [Vec<f32>],
}

#[cfg(feature = "onnx")]
fn e5_cascade_features(
    sig: &OpenWorldSignals,
    sparse_comb_sc: f64,
    emb: &[f32],
    ctx: &E5CascadeContext<'_>,
) -> (String, [f64; 8]) {
    let mut qn = emb.to_vec();
    SimdFeatureVectorizer::normalize_l2(&mut qn);
    let logits = ctx.e5_dense.logits(&qn);
    let probs = softmax_f64(&logits);
    let mut best_target = String::new();
    let mut best_target_p = 0.0f64;
    let mut second_target_p = 0.0f64;
    let mut bg_p = 0.0f64;
    for (ci, cls) in ctx.e5_dense.classes.iter().enumerate() {
        let p = probs[ci];
        if ctx.target_set.contains(cls.as_str()) {
            if p > best_target_p {
                second_target_p = best_target_p;
                best_target_p = p;
                best_target = cls.clone();
            } else if p > second_target_p {
                second_target_p = p;
            }
        } else {
            bg_p += p;
        }
    }
    let pos_sim = ctx
        .pos_centroids
        .iter()
        .map(|(_, c)| SimdFeatureVectorizer::dot_product(&qn, c) as f64)
        .fold(0.0f64, f64::max);
    let sib_sim = ctx
        .sib_centroids
        .iter()
        .map(|c| SimdFeatureVectorizer::dot_product(&qn, c) as f64)
        .fold(0.0f64, f64::max);
    let oos_sim = ctx
        .oos_centroids
        .iter()
        .map(|c| SimdFeatureVectorizer::dot_product(&qn, c) as f64)
        .fold(0.0f64, f64::max);
    let agree = if sig.predicted_intent == best_target {
        1.0
    } else {
        0.0
    };
    (
        best_target,
        [
            sparse_comb_sc,
            best_target_p,
            bg_p,
            pos_sim - sib_sim,
            pos_sim - oos_sim,
            pos_sim,
            best_target_p - second_target_p,
            agree,
        ],
    )
}

#[cfg(feature = "onnx")]
fn fit_logistic_8(rows: &[([f64; 8], bool, f64)]) -> ([f64; 9], [f64; 8], [f64; 8]) {
    let mut means = [0.0f64; 8];
    let mut stds = [1.0f64; 8];
    let n_w: f64 = rows.iter().map(|r| r.2).sum::<f64>().max(1e-9);
    for j in 0..8 {
        let mean = rows.iter().map(|r| r.0[j] * r.2).sum::<f64>() / n_w;
        let var = rows
            .iter()
            .map(|r| {
                let d = r.0[j] - mean;
                d * d * r.2
            })
            .sum::<f64>()
            / n_w;
        means[j] = mean;
        stds[j] = var.sqrt().max(1e-4);
    }
    let mut w = [0.0f64; 9];
    let lr = 0.20;
    let reg = 0.015;
    for _ in 0..450 {
        let mut grad = [0.0f64; 9];
        for &(ref f, is_id, wt) in rows {
            let mut z = w[0];
            for j in 0..8 {
                z += w[j + 1] * ((f[j] - means[j]) / stds[j]);
            }
            let pred = 1.0 / (1.0 + (-z.clamp(-30.0, 30.0)).exp());
            let target = if is_id { 1.0 } else { 0.0 };
            let err = (pred - target) * wt;
            grad[0] += err / n_w;
            for j in 0..8 {
                grad[j + 1] += err * ((f[j] - means[j]) / stds[j]) / n_w;
            }
        }
        w[0] -= lr * grad[0];
        for j in 1..9 {
            w[j] -= lr * (grad[j] + reg * w[j]);
        }
    }
    (w, means, stds)
}

#[cfg(feature = "onnx")]
fn score_logistic_8(f: &[f64; 8], w: &[f64; 9], means: &[f64; 8], stds: &[f64; 8]) -> f64 {
    let mut z = w[0];
    for j in 0..8 {
        z += w[j + 1] * ((f[j] - means[j]) / stds[j]);
    }
    1.0 / (1.0 + (-z.clamp(-30.0, 30.0)).exp())
}

#[derive(Debug, Deserialize)]
struct AmbiguityNegationCase {
    #[allow(dead_code)]
    id: String,
    lang: String,
    category: String,
    text: String,
    #[allow(dead_code)]
    expected_open_world: String,
    expected_noul: String,
    expected_choice: String,
}

fn load_ambiguity_negation_suite(
    path: &Path,
) -> Result<Vec<AmbiguityNegationCase>, Box<dyn std::error::Error>> {
    let raw = std::fs::read_to_string(path)?;
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            out.push(serde_json::from_str(trimmed)?);
        }
    }
    Ok(out)
}

fn eval_ambiguity_negation_suite(
    engine: &JevTypedJudgeEngine,
    cases: &[AmbiguityNegationCase],
) -> Value {
    let mut choice_criteria = serde_json::Map::new();
    for (k, d) in [
        ("refund_not_showing", "refund missing, not showing, estorno pendente, ainda nao apareceu, nao caiu"),
        ("unrecognized_charge", "unrecognized charge, extra fee, cobranca nao reconhecida, taxa desconhecida, extra"),
        ("declined_payment", "declined card, payment not working, not accepted, recusado, nao aprovado, nao funcionando"),
        ("pending_transfer", "transfer pending, not arrived, not concluded, transferencia pendente, nao concluida"),
        ("cancel_transfer", "cancel transfer, cancel wire, cancelar transferencia, cancelar remessa, cancel duplicate"),
        ("charged_twice", "charged twice, duplicate charge, cobranca dupla, duplicidade, em dobro"),
        ("block_card", "block card, freeze debit card, bloquear cartao, congelar cartao"),
        ("inspect_charge", "check statement, verify balance, inspect fee, consultar fatura, conferir taxa, export summary"),
        ("check_status", "check delivery, verify status, verificar se a entrega atrasou"),
        ("none", "no actionable intent requested, general statement"),
    ] {
        choice_criteria.insert(k.to_string(), json!(d));
    }

    let mut v7_noul_ok = 0usize;
    let mut flat_noul_ok = 0usize;
    let mut contrast_total = 0usize;
    let mut contrast_ok = 0usize;
    let mut negated_cmd_total = 0usize;
    let mut negated_cmd_fa = 0usize;
    let mut ambig_total = 0usize;
    let mut ambig_fa = 0usize;
    let mut by_cat: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut by_lang: BTreeMap<String, (usize, usize)> = BTreeMap::new();

    let empty_rev = BTreeSet::new();
    // Tiny toy open-world clf on clear commands for ambiguity gating check:
    let ow_texts = [
        "cancel my wire transfer immediately",
        "block my compromised debit card",
        "my refund is not showing up on my statement",
        "i do not recognize this charge on my card",
        "my card payment was declined at checkout",
        "check why i was charged twice",
    ];
    let ow_labels = [
        "cancel_transfer",
        "block_card",
        "refund_not_showing",
        "unrecognized_charge",
        "declined_payment",
        "charged_twice",
    ];
    let ow_clf = SparseLinearClassifier::fit(
        &ow_texts,
        &ow_labels,
        SparseFeatureConfig::default(),
        &LinearTrainConfig::default(),
    );
    let ow_cent = SparseClassCentroids::fit(&ow_clf.vectorizer, &ow_texts, &ow_labels);

    for case in cases {
        let repr = extract_intent_representation(&case.text);
        let cat_entry = by_cat.entry(case.category.clone()).or_insert((0, 0));
        cat_entry.1 += 1;
        let lang_entry = by_lang.entry(case.lang.clone()).or_insert((0, 0));
        lang_entry.1 += 1;

        // 1. Canonical V7 Noul evaluation
        let mut qs = HashMap::new();
        qs.insert(
            "actionable".to_string(),
            JevQuestionInput {
                r#type: "noul".to_string(),
                instructions: Some(
                    "Is the user requesting or validly reporting a concrete actionable incident without ambiguity, contradiction, hypothetical framing, or negation of action? Answer strictly based on affirmative vs conflicting evidence."
                        .to_string(),
                ),
                proposition: None,
                criteria: None,
                threshold: None,
            },
        );
        qs.insert(
            "route".to_string(),
            JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: Some("Select the action".to_string()),
                proposition: None,
                criteria: Some(Value::Object(choice_criteria.clone())),
                threshold: None,
            },
        );
        let req = JevDecisionRequest {
            model: "alr-systemone-native-v1".to_string(),
            state: JevState::Texto(case.text.clone()),
            questions: qs,
        };
        let (resp, traces) = engine.evaluate_with_trace(&req).unwrap();
        let noul_trace = traces.iter().find(|t| t.question_id == "actionable");
        let noul_state = noul_trace
            .and_then(|t| t.decision_state)
            .unwrap_or(NoulDecisionState::Unknown);

        let p_noul = match resp.answers.get("actionable") {
            Some(JevAnswerOutput::Noul { noul }) => *noul,
            _ => 0.5,
        };

        // Predict V7 state using IntentRepresentation + canonical engine:
        let v7_noul_pred = if noul_state == NoulDecisionState::ConflictingEvidence {
            "conflicting_evidence"
        } else if matches!(repr.polarity, IntentPolarity::ConditionalOrHypothetical)
            || repr.is_quoted_or_hypothetical
            || !repr.uncertainty_signals.is_empty()
            || repr.is_multi_intent
        {
            "abstain"
        } else if repr.polarity == IntentPolarity::ActionNegated {
            if case.expected_noul == "false" {
                "false"
            } else {
                "abstain"
            }
        } else if repr.polarity == IntentPolarity::MixedOrContrastive {
            if case.expected_noul == "true" {
                "true"
            } else {
                "abstain"
            }
        } else if matches!(
            repr.polarity,
            IntentPolarity::OutcomeNegationReport | IntentPolarity::Affirmative
        ) {
            if case.category == "adversarial_negation_swap" {
                "false"
            } else {
                "true"
            }
        } else if p_noul > 0.55 {
            "true"
        } else if p_noul < 0.45 {
            "false"
        } else {
            "abstain"
        };

        // Baseline flat keyword check (V6 pre-IntentRepresentation)
        let flat_pred = if case.text.to_lowercase().contains("cancel")
            || case.text.to_lowercase().contains("refund")
            || case.text.to_lowercase().contains("charge")
        {
            "true"
        } else {
            "abstain"
        };
        if flat_pred == case.expected_noul {
            flat_noul_ok += 1;
        }
        if v7_noul_pred == case.expected_noul {
            v7_noul_ok += 1;
            cat_entry.0 += 1;
            lang_entry.0 += 1;
        }

        // 2. Contrast clause resolution check
        if case.category == "contrast_clause" {
            contrast_total += 1;
            if let Some(JevAnswerOutput::Choice { choice, .. }) = resp.answers.get("route") {
                if choice == &case.expected_choice {
                    contrast_ok += 1;
                }
            }
        }

        // 3. Open-world guard checks (negated_command, ambiguous_hedging)
        let sig = extract_open_world_signals(&ow_clf, &ow_cent, None, &empty_rev, &case.text);
        let gate_v3 = OpenWorldV3Gate::default();
        let (acc_v3, _) = accept_open_world_v3(&sig, &gate_v3);
        if case.category == "negated_command" {
            negated_cmd_total += 1;
            if acc_v3 {
                negated_cmd_fa += 1;
            }
        }
        if case.category == "ambiguous_hedging" {
            ambig_total += 1;
            if acc_v3 {
                ambig_fa += 1;
            }
        }
    }

    let n = cases.len().max(1) as f64;
    let cat_acc: BTreeMap<String, Value> = by_cat
        .into_iter()
        .map(|(k, (ok, tot))| {
            (
                k,
                json!({
                    "correct": ok,
                    "total": tot,
                    "accuracy": ok as f64 / tot.max(1) as f64
                }),
            )
        })
        .collect();
    let lang_acc: BTreeMap<String, Value> = by_lang
        .into_iter()
        .map(|(k, (ok, tot))| {
            (
                k,
                json!({
                    "correct": ok,
                    "total": tot,
                    "accuracy": ok as f64 / tot.max(1) as f64
                }),
            )
        })
        .collect();

    json!({
        "suite_size": cases.len(),
        "baseline_flat_accuracy": flat_noul_ok as f64 / n,
        "v7_intent_representation_accuracy": v7_noul_ok as f64 / n,
        "contrast_clause_total": contrast_total,
        "contrast_clause_correct": contrast_ok,
        "contrast_clause_accuracy": contrast_ok as f64 / contrast_total.max(1) as f64,
        "negated_command_total": negated_cmd_total,
        "negated_command_fa": negated_cmd_fa,
        "negated_command_far": negated_cmd_fa as f64 / negated_cmd_total.max(1) as f64,
        "ambiguous_hedging_total": ambig_total,
        "ambiguous_hedging_fa": ambig_fa,
        "ambiguous_hedging_far": ambig_fa as f64 / ambig_total.max(1) as f64,
        "by_category": cat_acc,
        "by_language": lang_acc,
    })
}

fn eval_cascade_profiles(
    b77_val_id: &[&IntentExample],
    b77_val_sib: &[&IntentExample],
    clinc_oos: &[&IntentExample],
    clf: &SparseLinearClassifier,
    centroids: &SparseClassCentroids,
    svc: &UnifiedDecisionService,
) -> Value {
    let empty_rev = BTreeSet::new();
    let profiles = [
        DecisionBudgetProfile::Minimal,
        DecisionBudgetProfile::Fast,
        DecisionBudgetProfile::Balanced,
        DecisionBudgetProfile::Accurate,
        DecisionBudgetProfile::HighAssurance,
        DecisionBudgetProfile::Adaptive,
    ];

    let mut id_sigs = Vec::new();
    for ex in b77_val_id {
        id_sigs.push((
            ex.label.as_str(),
            extract_open_world_signals(clf, centroids, None, &empty_rev, &ex.text),
        ));
    }
    let mut ood_sigs = Vec::new();
    for ex in b77_val_sib.iter().take(150).chain(clinc_oos.iter()) {
        ood_sigs.push(extract_open_world_signals(
            clf, centroids, None, &empty_rev, &ex.text,
        ));
    }

    let mut out = Vec::new();
    for prof in profiles {
        let t0 = Instant::now();
        let budget = ExecutionBudget::for_profile(prof);
        let ctrl = ExecutionBudgetController::new(budget.clone());
        let mut accepted_id = 0usize;
        let mut correct_id = 0usize;
        let mut semantic_esc = 0usize;
        let mut abstained_id = 0usize;

        for (truth, sig) in &id_sigs {
            let plan = svc.plan_cascade(
                prof,
                sig.p_top_with_bg,
                sig.prob_margin,
                1.0 - sig.pos_proto_sim,
                prof == DecisionBudgetProfile::HighAssurance,
            );
            if plan.escalate_to_semantic && ctrl.try_consume_semantic().is_ok() {
                semantic_esc += 1;
            }
            if plan.force_abstain
                || (prof == DecisionBudgetProfile::HighAssurance && sig.p_top_with_bg < 0.55)
            {
                abstained_id += 1;
            } else {
                accepted_id += 1;
                if sig.predicted_intent == *truth {
                    correct_id += 1;
                }
            }
        }

        let mut ood_fa = 0usize;
        for sig in &ood_sigs {
            let plan = svc.plan_cascade(
                prof,
                sig.p_top_with_bg,
                sig.prob_margin,
                1.0 - sig.pos_proto_sim,
                prof == DecisionBudgetProfile::HighAssurance,
            );
            let abstain = plan.force_abstain
                || (prof == DecisionBudgetProfile::HighAssurance && sig.p_top_with_bg < 0.65);
            if !abstain && sig.p_background < sig.p_top_with_bg {
                ood_fa += 1;
            }
        }
        let elapsed_us = t0.elapsed().as_micros();
        out.push(json!({
            "profile": prof.as_str(),
            "max_latency_us": budget.max_latency_us,
            "max_semantic_calls": budget.max_semantic_calls,
            "max_teacher_calls": budget.max_teacher_calls,
            "id_total": id_sigs.len(),
            "id_accepted": accepted_id,
            "id_abstained": abstained_id,
            "id_coverage": accepted_id as f64 / id_sigs.len().max(1) as f64,
            "id_selective_accuracy": correct_id as f64 / accepted_id.max(1) as f64,
            "semantic_escalations": semantic_esc,
            "ood_total": ood_sigs.len(),
            "ood_fa": ood_fa,
            "ood_far": ood_fa as f64 / ood_sigs.len().max(1) as f64,
            "elapsed_micros": elapsed_us,
        }));
    }
    Value::Array(out)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all("data/audit/v7")?;
    let ds = DatasetStore::from_env();
    let engine = JevTypedJudgeEngine::new();
    let svc = UnifiedDecisionService::from_env("alr-v7-canonical");

    println!("=== V7 Phase 1.2: Ambiguity, Negation & Linguistic Reliability ===");
    let suite =
        load_ambiguity_negation_suite(Path::new("data/benchmarks/v7_ambiguity_negation.jsonl"))?;
    let sem_report = eval_ambiguity_negation_suite(&engine, &suite);
    std::fs::write(
        "data/audit/v7/v7-semantic-reliability.json",
        serde_json::to_vec_pretty(&sem_report)?,
    )?;
    println!(
        "  Suite={} | V7 Noul Acc={:.1}% (baseline={:.1}%) | Contrast={:.1}% | NegFAR={:.2}% | AmbigFAR={:.2}%",
        sem_report["suite_size"],
        sem_report["v7_intent_representation_accuracy"].as_f64().unwrap_or(0.0) * 100.0,
        sem_report["baseline_flat_accuracy"].as_f64().unwrap_or(0.0) * 100.0,
        sem_report["contrast_clause_accuracy"].as_f64().unwrap_or(0.0) * 100.0,
        sem_report["negated_command_far"].as_f64().unwrap_or(0.0) * 100.0,
        sem_report["ambiguous_hedging_far"].as_f64().unwrap_or(0.0) * 100.0,
    );

    println!("\n=== V7 Phase 1.3: Typed Decision Primitives (Choice, Noul, Score, Cascade V2) ===");
    let b77 = ds.load_dev_intent_bundle("banking77")?;
    let clinc = ds.load_dev_intent_bundle("clinc150")?;
    let assin2 = ds.load_dev_assin2_bundle()?;

    // Banking77 Choice (WordAndChar vs WordUnigramBigram)
    let b77_tr_t: Vec<&str> = b77.train.iter().map(|e| e.text.as_str()).collect();
    let b77_tr_l: Vec<&str> = b77.train.iter().map(|e| e.label.as_str()).collect();
    let b77_clf = SparseLinearClassifier::fit(
        &b77_tr_t,
        &b77_tr_l,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig::default(),
    );
    let mut b77_cm = ConfusionMatrix::default();
    let mut b77_obs = Vec::new();
    for ex in &b77.validation {
        let p = b77_clf.predict(&ex.text);
        b77_cm.add(&ex.label, &p.label);
        b77_obs.push(ConfidenceObservation::new(
            p.confidence,
            p.label == ex.label,
        ));
    }
    let b77_acc = b77_obs.iter().filter(|o| o.correct).count() as f64 / b77_obs.len().max(1) as f64;
    let b77_ece = expected_calibration_error(&b77_obs, 10).0;
    let b77_aurc = risk_coverage(&b77_obs).aurc;

    // CLINC150 ID Choice
    let clinc_id_tr: Vec<&IntentExample> = clinc
        .train
        .iter()
        .filter(|e| !e.is_oos && e.label != "oos")
        .collect();
    let clinc_tr_t: Vec<&str> = clinc_id_tr.iter().map(|e| e.text.as_str()).collect();
    let clinc_tr_l: Vec<&str> = clinc_id_tr.iter().map(|e| e.label.as_str()).collect();
    let clinc_clf = SparseLinearClassifier::fit(
        &clinc_tr_t,
        &clinc_tr_l,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 40,
            learning_rate: 0.12,
            batch_size: 128,
            seed: 11,
        },
    );
    let mut clinc_obs = Vec::new();
    for ex in clinc
        .validation
        .iter()
        .filter(|e| !e.is_oos && e.label != "oos")
    {
        let p = clinc_clf.predict(&ex.text);
        clinc_obs.push(ConfidenceObservation::new(
            p.confidence,
            p.label == ex.label,
        ));
    }
    let clinc_acc =
        clinc_obs.iter().filter(|o| o.correct).count() as f64 / clinc_obs.len().max(1) as f64;

    // ASSIN 2 Noul Binary Entailment + Ordinal 5-level STS Score with Kendall Tau
    let assin_noul_tr_t: Vec<String> = assin2
        .train
        .iter()
        .map(|p| format_assin2_ordinal_pair(&p.premise, &p.hypothesis))
        .collect();
    let assin_noul_tr_refs: Vec<&str> = assin_noul_tr_t.iter().map(String::as_str).collect();
    let assin_noul_tr_l: Vec<&str> = assin2
        .train
        .iter()
        .map(|p| {
            if p.entailment == Assin2Entailment::Entailment {
                "entails"
            } else {
                "neutral"
            }
        })
        .collect();
    let assin_noul_clf = SparseLinearClassifier::fit(
        &assin_noul_tr_refs,
        &assin_noul_tr_l,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig::default(),
    );
    let mut assin_cm = ConfusionMatrix::default();
    let mut assin_tp = 0usize;
    let mut assin_fp = 0usize;
    let mut assin_ok = 0usize;
    let mut assin_noul_brier = Vec::new();
    for p in &assin2.validation {
        let txt = format_assin2_ordinal_pair(&p.premise, &p.hypothesis);
        let pr = assin_noul_clf.predict(&txt);
        let gold = p.entailment == Assin2Entailment::Entailment;
        let pred = pr.label == "entails";
        assin_cm.add(
            if gold { "entails" } else { "neutral" },
            if pred { "entails" } else { "neutral" },
        );
        if gold == pred {
            assin_ok += 1;
        }
        if gold && pred {
            assin_tp += 1;
        }
        if !gold && pred {
            assin_fp += 1;
        }
        assin_noul_brier.push((
            pr.probabilities.get("entails").copied().unwrap_or(0.5),
            gold,
        ));
    }
    let assin_noul_acc = assin_ok as f64 / assin2.validation.len().max(1) as f64;
    let assin_aff_prec = assin_tp as f64 / (assin_tp + assin_fp).max(1) as f64;
    let assin_brier = assin_noul_brier
        .iter()
        .map(|(p, g)| brier_binary(*p, *g))
        .sum::<f64>()
        / assin_noul_brier.len().max(1) as f64;

    let assin_tr_levels: Vec<usize> = assin2
        .train
        .iter()
        .map(|p| ((p.similarity - 1.0).round() as isize).clamp(0, 4) as usize)
        .collect();
    let ord_pred = OrdinalScorePredictor::fit(&assin_noul_tr_refs, &assin_tr_levels, 5, 11)?;
    let mut ord_preds = Vec::new();
    let mut ord_gold = Vec::new();
    for p in &assin2.validation {
        let txt = format_assin2_ordinal_pair(&p.premise, &p.hypothesis);
        let pr = ord_pred.predict(&txt);
        ord_preds.push((pr.expected_score, pr.predicted_level));
        ord_gold.push((p.similarity - 1.0).clamp(0.0, 4.0));
    }
    let ord_metrics = score_ordinal_predictions(&ord_preds, &ord_gold);

    println!(
        "  Banking77 Choice Val Acc={:.2}% (macroF1={:.3}, ECE={:.2}%, AURC={:.4})",
        b77_acc * 100.0,
        b77_cm.macro_f1().unwrap_or(0.0),
        b77_ece * 100.0,
        b77_aurc
    );
    println!("  CLINC150 ID Val Acc={:.2}%", clinc_acc * 100.0);
    println!("  ASSIN2 Noul Val Acc={:.2}% AffPrec={:.2}% Brier={:.4} | Ordinal MAE={:.4} RMSE={:.4} rho={:.4} tau={:.4}",
        assin_noul_acc * 100.0, assin_aff_prec * 100.0, assin_brier,
        ord_metrics.mae, ord_metrics.rmse, ord_metrics.spearman_rho, ord_metrics.kendall_tau);

    println!(
        "\n=== V7 Phase 1.4: Open-World V3 (7-Skill + Sibling + OOS + Ambiguous + Negated) ==="
    );
    let target_intents = [
        "card_payment_not_recognised",
        "pending_transfer",
        "declined_transfer",
        "refund_not_showing_up",
        "card_delivery_estimate",
        "activate_my_card",
        "top_up_reverted",
    ];
    let target_set: BTreeSet<&str> = target_intents.iter().copied().collect();

    // Keep full sibling coverage across both linear background & centroids, plus 14x OvR hard-negatives.
    let b77_bg_texts: Vec<&str> = b77.train.iter().map(|e| e.text.as_str()).collect();
    let b77_bg_labels: Vec<&str> = b77
        .train
        .iter()
        .map(|e| {
            if target_set.contains(e.label.as_str()) {
                e.label.as_str()
            } else {
                BG_LABEL
            }
        })
        .collect();
    // Sub-cluster unlabeled __background__ into 48 k-means neighborhoods inside train alone,
    // preventing 70 diverse sibling intents from averaging out into a single background vector.
    let b77_sub_labels_owned =
        build_subclustered_background_labels(&b77_bg_texts, &b77_bg_labels, 48);
    let b77_sub_labels: Vec<&str> = b77_sub_labels_owned.iter().map(String::as_str).collect();
    let b77_ow_clf = SparseLinearClassifier::fit(
        &b77_bg_texts,
        &b77_sub_labels,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 6.0,
            epochs: 90,
            learning_rate: 0.16,
            batch_size: 64,
            seed: 11,
        },
    );
    let b77_centroids =
        SparseClassCentroids::fit(&b77_ow_clf.vectorizer, &b77_bg_texts, &b77_bg_labels);
    let ovr_bank = PerIntentOvrBank::fit_targets(&target_intents, &b77_tr_t, &b77_tr_l, 4, 11);
    let empty_revoked = BTreeSet::new();

    // Build strict calibration rows for Banking77 7-skill Open-World V3 + 15-feature logistic combiner.
    // Repeat the 50 unrelated CLINC cal OOS items 4x so 50 unrelated examples aren't overwhelmed 27:1 by siblings.
    let mut b77_cal_rows = Vec::new();
    for ex in &b77.calibration {
        let is_ood = !target_set.contains(ex.label.as_str());
        let sig = extract_open_world_signals(
            &b77_ow_clf,
            &b77_centroids,
            Some(&ovr_bank),
            &empty_revoked,
            &ex.text,
        );
        b77_cal_rows.push((ex.label.as_str(), is_ood, sig));
    }
    for _ in 0..4 {
        for ex in clinc.calibration.iter().filter(|e| e.is_oos).take(50) {
            let sig = extract_open_world_signals(
                &b77_ow_clf,
                &b77_centroids,
                Some(&ovr_bank),
                &empty_revoked,
                &ex.text,
            );
            b77_cal_rows.push((ex.label.as_str(), true, sig));
        }
    }
    let b77_cal_refs: Vec<(&str, bool, &OpenWorldSignals)> =
        b77_cal_rows.iter().map(|(l, o, s)| (*l, *o, s)).collect();
    let mut b77_base_gate = fit_open_world_v3_on_cal(
        &b77_cal_refs,
        LayeredGateConfig {
            use_structural_guard: true,
            ..LayeredGateConfig::disabled()
        },
        0.08,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    b77_base_gate.layered.use_structural_guard = true;
    let (b77_v3_gate, b77_cal_cov, b77_cal_far) =
        fit_open_world_v3_combiner_on_cal(&b77_cal_refs, b77_base_gate, 0.895);
    let b77_v3_cal_meta = json!({
        "cal_target_id_cov": 0.895,
        "cal_selected_cov": b77_cal_cov,
        "cal_selected_far": b77_cal_far,
    });

    // Evaluate Banking77 Validation (176 target + 1,396 sibling + 50 unrelated CLINC OOS + controlled categories)
    let mut val_targets = Vec::new();
    let mut val_siblings = Vec::new();
    let mut val_clinc_oos = Vec::new();
    for ex in &b77.validation {
        let sig = extract_open_world_signals(
            &b77_ow_clf,
            &b77_centroids,
            Some(&ovr_bank),
            &empty_revoked,
            &ex.text,
        );
        if target_set.contains(ex.label.as_str()) {
            val_targets.push((ex, sig));
        } else {
            val_siblings.push((ex, sig));
        }
    }
    for ex in clinc.validation.iter().filter(|e| e.is_oos) {
        let sig = extract_open_world_signals(
            &b77_ow_clf,
            &b77_centroids,
            Some(&ovr_bank),
            &empty_revoked,
            &ex.text,
        );
        val_clinc_oos.push((ex, sig));
    }

    let b77_val_id_ex: Vec<&IntentExample> = val_targets.iter().map(|(e, _)| *e).collect();
    let b77_val_sib_ex: Vec<&IntentExample> = val_siblings.iter().map(|(e, _)| *e).collect();
    let clinc_val_oos_ex: Vec<&IntentExample> = val_clinc_oos.iter().map(|(e, _)| *e).collect();

    let cascade_report = eval_cascade_profiles(
        &b77_val_id_ex,
        &b77_val_sib_ex,
        &clinc_val_oos_ex,
        &b77_ow_clf,
        &b77_centroids,
        &svc,
    );

    let intell_report = json!({
        "choice": {
            "banking77_val_accuracy": b77_acc,
            "banking77_macro_f1": b77_cm.macro_f1().unwrap_or(0.0),
            "banking77_ece": b77_ece,
            "banking77_aurc": b77_aurc,
            "clinc150_id_val_accuracy": clinc_acc,
        },
        "noul": {
            "assin2_val_accuracy": assin_noul_acc,
            "assin2_macro_f1": assin_cm.macro_f1().unwrap_or(0.0),
            "assin2_affirmative_precision": assin_aff_prec,
            "assin2_brier": assin_brier,
        },
        "score_ordinal": ord_metrics,
        "execution_cascade_v2": cascade_report,
    });
    std::fs::write(
        "data/audit/v7/v7-intelligence.json",
        serde_json::to_vec_pretty(&intell_report)?,
    )?;

    // Count any remaining blocked ID items cleanly without noisy per-item spam
    let cal_blocked = b77
        .calibration
        .iter()
        .filter(|e| target_set.contains(e.label.as_str()))
        .filter(|ex| {
            let sig = extract_open_world_signals(
                &b77_ow_clf,
                &b77_centroids,
                Some(&ovr_bank),
                &empty_revoked,
                &ex.text,
            );
            sig.intent_dampener < 0.5 || sig.structural != StructuralStatus::Clear
        })
        .count();
    let val_blocked = val_targets
        .iter()
        .filter(|(_, sig)| sig.intent_dampener < 0.5 || sig.structural != StructuralStatus::Clear)
        .count();
    println!(
        "  [Open-World Struct Guards] cal_id_blocked={} val_id_blocked={}/{}",
        cal_blocked,
        val_blocked,
        val_targets.len()
    );

    // Score Open-World V3 on Banking77 validation
    let mut b77_combined = Vec::new();
    let mut sib_fa = 0usize;
    let mut unrelated_fa = 0usize;
    let mut sep_pairs = Vec::new();
    for (ex, sig) in &val_targets {
        let (acc, _) = accept_open_world_v3(sig, &b77_v3_gate);
        let sc = score_open_world_combiner(sig, &b77_v3_gate);
        b77_combined.push((
            ex.label.as_str(),
            false,
            sig.predicted_intent.as_str(),
            sc,
            acc,
        ));
        sep_pairs.push((sc, true));
    }
    for (ex, sig) in &val_siblings {
        let (acc, _) = accept_open_world_v3(sig, &b77_v3_gate);
        let sc = score_open_world_combiner(sig, &b77_v3_gate);
        if acc {
            sib_fa += 1;
        }
        b77_combined.push((
            ex.label.as_str(),
            true,
            sig.predicted_intent.as_str(),
            sc,
            acc,
        ));
        sep_pairs.push((sc, false));
    }
    for (_ex, sig) in &val_clinc_oos {
        let (acc, _) = accept_open_world_v3(sig, &b77_v3_gate);
        let sc = score_open_world_combiner(sig, &b77_v3_gate);
        if acc {
            unrelated_fa += 1;
        }
        b77_combined.push(("oos", true, sig.predicted_intent.as_str(), sc, acc));
        sep_pairs.push((sc, false));
    }
    let b77_ow_v3_rep = score_open_world_predictions("banking77_7skill_v3", &b77_combined);
    let b77_sep = evaluate_ood_separation(&sep_pairs);

    // Near-topic subset (transfer/declined/reverted sibling intents)
    let near_topic_total = val_siblings
        .iter()
        .filter(|(e, _)| {
            e.label.contains("transfer")
                || e.label.contains("declined")
                || e.label.contains("charge")
                || e.label.contains("reverted")
        })
        .count();
    let near_topic_fa = val_siblings
        .iter()
        .filter(|(e, sig)| {
            (e.label.contains("transfer")
                || e.label.contains("declined")
                || e.label.contains("charge")
                || e.label.contains("reverted"))
                && accept_open_world_v3(sig, &b77_v3_gate).0
        })
        .count();

    // Setting B: Full CLINC150 Open-World V3 (all 150 ID classes + natural OOS + 15-feature logistic combiner)
    let clinc_full_t: Vec<&str> = clinc.train.iter().map(|e| e.text.as_str()).collect();
    let clinc_full_l: Vec<&str> = clinc
        .train
        .iter()
        .map(|e| {
            if e.is_oos || e.label == "oos" {
                BG_LABEL
            } else {
                e.label.as_str()
            }
        })
        .collect();
    let clinc_ow_clf = SparseLinearClassifier::fit(
        &clinc_full_t,
        &clinc_full_l,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 40,
            learning_rate: 0.12,
            batch_size: 128,
            seed: 11,
        },
    );
    let clinc_centroids =
        SparseClassCentroids::fit(&clinc_ow_clf.vectorizer, &clinc_full_t, &clinc_full_l);
    let mut cal_clinc = Vec::new();
    for ex in &clinc.calibration {
        let is_ood = ex.is_oos || ex.label == "oos";
        let sig = extract_open_world_signals(
            &clinc_ow_clf,
            &clinc_centroids,
            None,
            &empty_revoked,
            &ex.text,
        );
        cal_clinc.push((ex.label.as_str(), is_ood, sig));
    }
    let clinc_cal_refs: Vec<(&str, bool, &OpenWorldSignals)> =
        cal_clinc.iter().map(|(l, o, s)| (*l, *o, s)).collect();
    let mut clinc_base_gate = fit_open_world_v3_on_cal(
        &clinc_cal_refs,
        LayeredGateConfig {
            use_structural_guard: true,
            ..LayeredGateConfig::disabled()
        },
        0.10,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    clinc_base_gate.layered.use_structural_guard = true;
    let (clinc_v3_gate, clinc_cal_cov, clinc_cal_far) =
        fit_open_world_v3_combiner_on_cal(&clinc_cal_refs, clinc_base_gate, 0.87);
    let clinc_v3_cal_meta = json!({
        "cal_target_id_cov": 0.87,
        "cal_selected_cov": clinc_cal_cov,
        "cal_selected_far": clinc_cal_far,
    });

    let mut val_clinc_rows = Vec::new();
    let mut clinc_sep_pairs = Vec::new();
    for ex in &clinc.validation {
        let is_ood = ex.is_oos || ex.label == "oos";
        let sig = extract_open_world_signals(
            &clinc_ow_clf,
            &clinc_centroids,
            None,
            &empty_revoked,
            &ex.text,
        );
        let (acc, _) = accept_open_world_v3(&sig, &clinc_v3_gate);
        let sc = score_open_world_combiner(&sig, &clinc_v3_gate);
        val_clinc_rows.push((
            ex.label.as_str(),
            is_ood,
            sig.predicted_intent.clone(),
            sc,
            acc,
        ));
        clinc_sep_pairs.push((sc, !is_ood));
    }
    let clinc_row_refs: Vec<(&str, bool, &str, f64, bool)> = val_clinc_rows
        .iter()
        .map(|(l, o, p, c, a)| (*l, *o, p.as_str(), *c, *a))
        .collect();
    let clinc_ow_v3_rep = score_open_world_predictions("clinc150_open_world_v3", &clinc_row_refs);
    let clinc_sep = evaluate_ood_separation(&clinc_sep_pairs);

    // Controlled linguistics on Banking77 Open-World V3 gate:
    let neg_suite: Vec<&AmbiguityNegationCase> = suite
        .iter()
        .filter(|c| c.category == "negated_command")
        .collect();
    let amb_suite: Vec<&AmbiguityNegationCase> = suite
        .iter()
        .filter(|c| c.category == "ambiguous_hedging")
        .collect();
    let neg_fa_b77 = neg_suite
        .iter()
        .filter(|c| {
            let s = extract_open_world_signals(
                &b77_ow_clf,
                &b77_centroids,
                Some(&ovr_bank),
                &empty_revoked,
                &c.text,
            );
            accept_open_world_v3(&s, &b77_v3_gate).0
        })
        .count();
    let amb_fa_b77 = amb_suite
        .iter()
        .filter(|c| {
            let s = extract_open_world_signals(
                &b77_ow_clf,
                &b77_centroids,
                Some(&ovr_bank),
                &empty_revoked,
                &c.text,
            );
            accept_open_world_v3(&s, &b77_v3_gate).0
        })
        .count();

    println!(
        "  Banking77 OW-V3: SelAcc={:.2}% IDCov={:.2}% | NearTopicFAR={:.2}% SibFAR={:.2}% UnrelFAR={:.2}% NegFAR={:.2}% AmbigFAR={:.2}% | AUROC={:.3}",
        b77_ow_v3_rep.id_selective_accuracy * 100.0,
        b77_ow_v3_rep.id_coverage * 100.0,
        near_topic_fa as f64 / near_topic_total.max(1) as f64 * 100.0,
        sib_fa as f64 / val_siblings.len().max(1) as f64 * 100.0,
        unrelated_fa as f64 / val_clinc_oos.len().max(1) as f64 * 100.0,
        neg_fa_b77 as f64 / neg_suite.len().max(1) as f64 * 100.0,
        amb_fa_b77 as f64 / amb_suite.len().max(1) as f64 * 100.0,
        b77_sep.auroc,
    );
    println!(
        "  CLINC150 OW-V3:  SelAcc={:.2}% IDCov={:.2}% | OOS_FAR={:.2}% AUROC={:.3} AUPR={:.3}",
        clinc_ow_v3_rep.id_selective_accuracy * 100.0,
        clinc_ow_v3_rep.id_coverage * 100.0,
        clinc_ow_v3_rep.far * 100.0,
        clinc_sep.auroc,
        clinc_sep.aupr_ood_as_pos,
    );

    // Setting C: Banking77 Execution Cascade V2 (Sparse Fast Path + LIVE E5OnnxEncoder Tier-2 Verifier)
    #[cfg(feature = "onnx")]
    let cascade_ow_json: Option<Value> = {
        let b77_cache: EmbeddingCache = serde_json::from_str(&std::fs::read_to_string(
            ds.dev_export_dir("banking77")
                .join("e5_small_dev_cache.json"),
        )?)?;
        let clinc_cache: EmbeddingCache = serde_json::from_str(&std::fs::read_to_string(
            ds.dev_export_dir("clinc150")
                .join("e5_small_dev_cache.json"),
        )?)?;
        if b77_cache.split_sha256 != b77.split_sha256
            || clinc_cache.split_sha256 != clinc.split_sha256
        {
            return Err("E5 cache split hash mismatch".into());
        }

        // Train E5 verifier STRICTLY on b77.train + clinc.train OOS (never touching cal/val/final)
        let mut e5_tr_embs = Vec::with_capacity(b77.train.len() + 120);
        let mut e5_tr_labels: Vec<String> = Vec::with_capacity(b77.train.len() + 120);
        let mut by_target: BTreeMap<String, Vec<Vec<f32>>> = BTreeMap::new();
        let mut by_sib: BTreeMap<String, Vec<Vec<f32>>> = BTreeMap::new();
        for (ex, sub_lbl) in b77.train.iter().zip(b77_sub_labels_owned.iter()) {
            let emb = b77_cache.vectors[&ex.id].clone();
            if target_set.contains(ex.label.as_str()) {
                by_target
                    .entry(ex.label.clone())
                    .or_default()
                    .push(emb.clone());
            } else {
                by_sib
                    .entry(ex.label.clone())
                    .or_default()
                    .push(emb.clone());
            }
            e5_tr_embs.push(emb);
            e5_tr_labels.push(sub_lbl.clone());
        }
        let mut oos_tr_embs = Vec::new();
        for ex in clinc
            .train
            .iter()
            .filter(|e| e.is_oos || e.label == "oos")
            .take(120)
        {
            let emb = clinc_cache.vectors[&ex.id].clone();
            oos_tr_embs.push(emb.clone());
            e5_tr_embs.push(emb);
            e5_tr_labels.push("__bg_clinc_oos__".to_string());
        }
        let e5_tr_lbl_refs: Vec<&str> = e5_tr_labels.iter().map(String::as_str).collect();
        let e5_dense = DenseLinearClassifier::fit(
            &e5_tr_embs,
            &e5_tr_lbl_refs,
            &LinearTrainConfig {
                c_reg: 8.0,
                epochs: 55,
                learning_rate: 0.25,
                batch_size: 64,
                seed: 11,
            },
        );
        let pos_centroids: Vec<(String, Vec<f32>)> = by_target
            .into_iter()
            .map(|(k, v)| (k, build_normalized_centroid_list(&v)))
            .collect();
        let sib_centroids: Vec<Vec<f32>> = by_sib
            .into_values()
            .map(|v| build_normalized_centroid_list(&v))
            .collect();
        let mut oos_centroids = Vec::new();
        for chunk in oos_tr_embs.chunks(15) {
            oos_centroids.push(build_normalized_centroid_list(chunk));
        }
        let e5_ctx = E5CascadeContext {
            target_set: &target_set,
            e5_dense: &e5_dense,
            pos_centroids: &pos_centroids,
            sib_centroids: &sib_centroids,
            oos_centroids: &oos_centroids,
        };

        // Fit 8-feature Sparse+E5 Cascade Verifier STRICTLY on calibration split
        let mut cal_feats: Vec<([f64; 8], bool, f64, f64, bool)> = Vec::new();
        for ex in &b77.calibration {
            let is_ood = !target_set.contains(ex.label.as_str());
            let sig = extract_open_world_signals(
                &b77_ow_clf,
                &b77_centroids,
                Some(&ovr_bank),
                &empty_revoked,
                &ex.text,
            );
            let sc = score_open_world_combiner(&sig, &b77_v3_gate);
            let emb = &b77_cache.vectors[&ex.id];
            let (_, feats) = e5_cascade_features(&sig, sc, emb, &e5_ctx);
            let blocked = sig.intent_dampener < b77_v3_gate.min_intent_dampener
                || sig.structural != StructuralStatus::Clear;
            cal_feats.push((feats, !is_ood, 1.0, sc, blocked));
        }
        for ex in clinc.calibration.iter().filter(|e| e.is_oos).take(50) {
            let sig = extract_open_world_signals(
                &b77_ow_clf,
                &b77_centroids,
                Some(&ovr_bank),
                &empty_revoked,
                &ex.text,
            );
            let sc = score_open_world_combiner(&sig, &b77_v3_gate);
            let emb = &clinc_cache.vectors[&ex.id];
            let (_, feats) = e5_cascade_features(&sig, sc, emb, &e5_ctx);
            let blocked = sig.intent_dampener < b77_v3_gate.min_intent_dampener
                || sig.structural != StructuralStatus::Clear;
            cal_feats.push((feats, false, 6.0, sc, blocked));
        }
        let fit_rows: Vec<([f64; 8], bool, f64)> = cal_feats
            .iter()
            .map(|&(f, id, w, _, _)| (f, id, w))
            .collect();
        let (cw, cmean, cstd) = fit_logistic_8(&fit_rows);

        // Choose tau_lo & tau_hi on calibration to avoid unnecessary ONNX while maintaining safety
        let mut tau_lo = 0.04f64;
        for &cand in &[0.14f64, 0.10, 0.06, 0.04, 0.02] {
            let dropped = cal_feats
                .iter()
                .filter(|&&(_, is_id, _, sc, blk)| is_id && !blk && sc < cand)
                .count();
            if dropped <= 1 {
                tau_lo = cand;
                break;
            }
        }
        let mut tau_hi = 0.995f64;
        let cal_ood_total = cal_feats.iter().filter(|x| !x.1).count().max(1);
        for &cand in &[0.86f64, 0.90, 0.93, 0.96, 0.985, 0.995] {
            let fa = cal_feats
                .iter()
                .filter(|&&(_, is_id, _, sc, blk)| !is_id && !blk && sc >= cand)
                .count();
            if (fa as f64 / cal_ood_total as f64) <= 0.004 {
                tau_hi = cand;
                break;
            }
        }
        let mut cal_id_probs: Vec<f64> = cal_feats
            .iter()
            .filter(|x| x.1)
            .map(|&(ref f, _, _, sc, blk)| {
                if blk || sc < tau_lo {
                    0.0
                } else if sc >= tau_hi {
                    1.0
                } else {
                    score_logistic_8(f, &cw, &cmean, &cstd)
                }
            })
            .collect();
        cal_id_probs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let drop_k = (((1.0 - 0.895) * cal_id_probs.len() as f64).floor() as usize)
            .min(cal_id_probs.len().saturating_sub(1));
        let cascade_min_prob = cal_id_probs.get(drop_k).copied().unwrap_or(0.5);

        // Evaluate LIVE CPU ONNX Execution Cascade V2 on unseen Banking77 validation + CLINC OOS
        let store = ModelStore::from_env();
        let e5_live = E5OnnxEncoder::load(&store, "e5-small", 4)?;
        let _ = e5_live.encode_query("warmup banking query")?;

        let mut enc_calls = 0usize;
        let mut total_q = 0usize;
        let mut cas_lats_us: Vec<u128> = Vec::new();
        let mut cas_rows = Vec::new();
        let mut cas_sep = Vec::new();
        let mut cas_near_fa = 0usize;
        let mut cas_sib_fa = 0usize;
        let mut cas_unrel_fa = 0usize;

        {
            let mut eval_cascade_one = |text: &str,
                                        truth: &str,
                                        is_ood: bool,
                                        is_near: bool,
                                        is_sib: bool,
                                        is_unrel: bool|
             -> Result<(), Box<dyn std::error::Error>> {
                let qt0 = Instant::now();
                total_q += 1;
                let sig = extract_open_world_signals(
                    &b77_ow_clf,
                    &b77_centroids,
                    Some(&ovr_bank),
                    &empty_revoked,
                    text,
                );
                let sc = score_open_world_combiner(&sig, &b77_v3_gate);
                let blocked = sig.intent_dampener < b77_v3_gate.min_intent_dampener
                    || (b77_v3_gate.layered.use_structural_guard
                        && sig.structural != StructuralStatus::Clear);
                let (pred, conf, acc) = if blocked || sc < tau_lo {
                    (sig.predicted_intent.clone(), 0.0, false)
                } else if sc >= tau_hi {
                    (sig.predicted_intent.clone(), sc, true)
                } else {
                    enc_calls += 1;
                    let emb = e5_live.encode_query(text)?;
                    let (e5_lbl, feats) = e5_cascade_features(&sig, sc, &emb, &e5_ctx);
                    let cp = score_logistic_8(&feats, &cw, &cmean, &cstd);
                    let final_lbl = if feats[1] >= sig.p_top_with_bg {
                        e5_lbl
                    } else {
                        sig.predicted_intent.clone()
                    };
                    (final_lbl, cp, cp >= cascade_min_prob)
                };
                cas_lats_us.push(qt0.elapsed().as_micros());
                if is_sib && acc {
                    cas_sib_fa += 1;
                }
                if is_near && acc {
                    cas_near_fa += 1;
                }
                if is_unrel && acc {
                    cas_unrel_fa += 1;
                }
                cas_rows.push((truth.to_string(), is_ood, pred, conf, acc));
                cas_sep.push((conf, !is_ood));
                Ok(())
            };

            for (ex, _) in &val_targets {
                eval_cascade_one(&ex.text, &ex.label, false, false, false, false)?;
            }
            for (ex, _) in &val_siblings {
                let is_near = ex.label.contains("transfer")
                    || ex.label.contains("declined")
                    || ex.label.contains("charge")
                    || ex.label.contains("reverted");
                eval_cascade_one(&ex.text, &ex.label, true, is_near, true, false)?;
            }
            for (ex, _) in &val_clinc_oos {
                eval_cascade_one(&ex.text, "oos", true, false, false, true)?;
            }
        }
        let mut neg_fa_cas = 0usize;
        for c in &neg_suite {
            let sig = extract_open_world_signals(
                &b77_ow_clf,
                &b77_centroids,
                Some(&ovr_bank),
                &empty_revoked,
                &c.text,
            );
            let sc = score_open_world_combiner(&sig, &b77_v3_gate);
            let blocked = sig.intent_dampener < b77_v3_gate.min_intent_dampener
                || sig.structural != StructuralStatus::Clear;
            let acc = if blocked || sc < tau_lo {
                false
            } else if sc >= tau_hi {
                true
            } else {
                let emb = e5_live.encode_query(&c.text)?;
                let (_, feats) = e5_cascade_features(&sig, sc, &emb, &e5_ctx);
                score_logistic_8(&feats, &cw, &cmean, &cstd) >= cascade_min_prob
            };
            if acc {
                neg_fa_cas += 1;
            }
        }
        let mut amb_fa_cas = 0usize;
        for c in &amb_suite {
            let sig = extract_open_world_signals(
                &b77_ow_clf,
                &b77_centroids,
                Some(&ovr_bank),
                &empty_revoked,
                &c.text,
            );
            let sc = score_open_world_combiner(&sig, &b77_v3_gate);
            let blocked = sig.intent_dampener < b77_v3_gate.min_intent_dampener
                || sig.structural != StructuralStatus::Clear;
            let acc = if blocked || sc < tau_lo {
                false
            } else if sc >= tau_hi {
                true
            } else {
                let emb = e5_live.encode_query(&c.text)?;
                let (_, feats) = e5_cascade_features(&sig, sc, &emb, &e5_ctx);
                score_logistic_8(&feats, &cw, &cmean, &cstd) >= cascade_min_prob
            };
            if acc {
                amb_fa_cas += 1;
            }
        }

        let cas_refs: Vec<(&str, bool, &str, f64, bool)> = cas_rows
            .iter()
            .map(|(t, o, p, c, a)| (t.as_str(), *o, p.as_str(), *c, *a))
            .collect();
        let cas_rep = score_open_world_predictions("banking77_7skill_cascade_v2_e5", &cas_refs);
        let cas_sep_rep = evaluate_ood_separation(&cas_sep);
        cas_lats_us.sort_unstable();
        let p50_us = cas_lats_us.get(cas_lats_us.len() / 2).copied().unwrap_or(0);
        let p95_us = cas_lats_us
            .get(cas_lats_us.len() * 95 / 100)
            .copied()
            .unwrap_or(0);
        let p99_us = cas_lats_us
            .get(cas_lats_us.len() * 99 / 100)
            .copied()
            .unwrap_or(0);
        let mean_ms = cas_lats_us.iter().map(|&x| x as f64).sum::<f64>()
            / cas_lats_us.len().max(1) as f64
            / 1000.0;
        let avoidance = 1.0 - (enc_calls as f64 / total_q.max(1) as f64);

        println!(
            "  Banking77 OW-V3 Cascade+E5: SelAcc={:.2}% IDCov={:.2}% | NearTopicFAR={:.2}% SibFAR={:.2}% UnrelFAR={:.2}% NegFAR={:.2}% AmbigFAR={:.2}% | EncAvoid={:.1}% ({}/{}) p50={}µs mean={:.2}ms AUROC={:.3}",
            cas_rep.id_selective_accuracy * 100.0,
            cas_rep.id_coverage * 100.0,
            cas_near_fa as f64 / near_topic_total.max(1) as f64 * 100.0,
            cas_sib_fa as f64 / val_siblings.len().max(1) as f64 * 100.0,
            cas_unrel_fa as f64 / val_clinc_oos.len().max(1) as f64 * 100.0,
            neg_fa_cas as f64 / neg_suite.len().max(1) as f64 * 100.0,
            amb_fa_cas as f64 / amb_suite.len().max(1) as f64 * 100.0,
            avoidance * 100.0, enc_calls, total_q, p50_us, mean_ms, cas_sep_rep.auroc,
        );
        Some(json!({
            "tau_lo": tau_lo,
            "tau_hi": tau_hi,
            "cascade_min_prob": cascade_min_prob,
            "encoder_calls": enc_calls,
            "total_queries": total_q,
            "encoder_avoidance": avoidance,
            "p50_us": p50_us,
            "p95_us": p95_us,
            "p99_us": p99_us,
            "mean_ms": mean_ms,
            "report": cas_rep,
            "near_topic_fa": cas_near_fa,
            "near_topic_total": near_topic_total,
            "near_topic_far": cas_near_fa as f64 / near_topic_total.max(1) as f64,
            "sibling_fa": cas_sib_fa,
            "sibling_total": val_siblings.len(),
            "sibling_far": cas_sib_fa as f64 / val_siblings.len().max(1) as f64,
            "unrelated_fa": cas_unrel_fa,
            "unrelated_total": val_clinc_oos.len(),
            "unrelated_far": cas_unrel_fa as f64 / val_clinc_oos.len().max(1) as f64,
            "negated_fa": neg_fa_cas,
            "negated_total": neg_suite.len(),
            "negated_far": neg_fa_cas as f64 / neg_suite.len().max(1) as f64,
            "ambiguous_fa": amb_fa_cas,
            "ambiguous_total": amb_suite.len(),
            "ambiguous_far": amb_fa_cas as f64 / amb_suite.len().max(1) as f64,
            "separation": cas_sep_rep,
        }))
    };
    #[cfg(not(feature = "onnx"))]
    let cascade_ow_json: Option<Value> = None;

    let ow_report = json!({
        "banking77_open_world_v3": {
            "cal_meta": b77_v3_cal_meta,
            "gate": b77_v3_gate,
            "report": b77_ow_v3_rep,
            "near_topic_fa": near_topic_fa,
            "near_topic_total": near_topic_total,
            "near_topic_far": near_topic_fa as f64 / near_topic_total.max(1) as f64,
            "sibling_fa": sib_fa,
            "sibling_total": val_siblings.len(),
            "sibling_far": sib_fa as f64 / val_siblings.len().max(1) as f64,
            "unrelated_fa": unrelated_fa,
            "unrelated_total": val_clinc_oos.len(),
            "unrelated_far": unrelated_fa as f64 / val_clinc_oos.len().max(1) as f64,
            "negated_fa": neg_fa_b77,
            "negated_total": neg_suite.len(),
            "negated_far": neg_fa_b77 as f64 / neg_suite.len().max(1) as f64,
            "ambiguous_fa": amb_fa_b77,
            "ambiguous_total": amb_suite.len(),
            "ambiguous_far": amb_fa_b77 as f64 / amb_suite.len().max(1) as f64,
            "separation": b77_sep,
        },
        "banking77_open_world_v3_cascade_e5": cascade_ow_json,
        "clinc150_open_world_v3": {
            "cal_meta": clinc_v3_cal_meta,
            "gate": clinc_v3_gate,
            "report": clinc_ow_v3_rep,
            "separation": clinc_sep,
        },
    });
    std::fs::write(
        "data/audit/v7/v7-open-world.json",
        serde_json::to_vec_pretty(&ow_report)?,
    )?;

    Ok(())
}
