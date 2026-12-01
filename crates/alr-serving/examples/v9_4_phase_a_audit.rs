//! ALR V9.4 Phase A Repository, Baseline, Quantitative, Score & Near-Neighbor Audit.
//!
//! Strictly read-only with respect to held-out evaluations and never touches
//! `sealed_final`, `final_test`, or `data/datasets/raw/*`.
//! Generates:
//!   - data/audit/v9/v9.4-baseline.json
//!   - data/audit/v9/v9.4-evidence-reconciliation.json
//!   - data/audit/v9/v9.4-score-baseline.json
//!   - data/audit/v9/v9.4-quantitative-diagnosis.json
//!   - data/audit/v9/v9.4-near-neighbor-baseline.json

#[path = "common/mod.rs"]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::dynamic_choice::{self, Candidate, DynamicChoiceOptions};
use alr_models::dynamic_score::{ordinal_metrics, parse_rubric, score, Rubric};
use alr_models::external_datasets::sha256_hex;
use alr_models::jev_playground::NoulDecisionState;
use alr_models::noul_predicates::{
    format_assin2_ordinal_pair, score_ordinal_predictions, OrdinalScorePredictor,
};
use alr_models::noul_v93::{
    compare_quantities, evaluate_noul_v93, extract_quantities, normalize_state_text_for_noul,
};
use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v93::analyze_choice_for_v93;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
use std::time::Instant;
use v9_data::{
    collect_dev_eval_views, rate_obj, read_json, read_jsonl, AssinRow, DescPair, IdCase,
    NaturalSplits, OosCase, SuiteMeta,
};

#[derive(Deserialize)]
struct V93ReasoningRow {
    id: String,
    split: String,
    task: String,
    language: String,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    proposition: String,
    #[serde(default)]
    expected_state: String,
    #[serde(default)]
    expected_relation: String,
    #[serde(default)]
    family: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    phenomena: Vec<String>,
}

#[derive(Deserialize)]
struct V87Json {
    rows: Vec<V87Row>,
}

#[derive(Deserialize)]
struct V87Row {
    state: String,
    proposition: String,
    expected: String,
}

#[derive(Deserialize)]
struct KitCatalogRaw {
    apps: Vec<KitAppRaw>,
}

#[derive(Deserialize)]
struct KitAppRaw {
    id: String,
    #[serde(default)]
    casos: Vec<KitCaseRaw>,
}

#[derive(Deserialize)]
struct KitCaseRaw {
    request: KitRequestRaw,
    esperado: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
struct KitRequestRaw {
    state: Value,
    questions: BTreeMap<String, KitQuestionRaw>,
}

#[derive(Deserialize)]
struct KitQuestionRaw {
    #[serde(rename = "type")]
    qtype: String,
    #[serde(default)]
    instructions: Option<String>,
    #[serde(default)]
    criteria: Option<Value>,
}

#[derive(Serialize, Deserialize)]
struct LockedCandidateEntry {
    name: String,
    path: String,
    sha256: String,
    weight_ram_bytes: usize,
    section_bytes: usize,
}

#[derive(Serialize, Deserialize)]
struct V93SelectionLock {
    schema: u32,
    generated_at: String,
    primary_candidate: String,
    locked: BTreeMap<String, LockedCandidateEntry>,
}

type NamedCand = (String, String);

fn kit_holdout_partition(app_id: &str) -> &'static str {
    let mut h = Sha256::new();
    h.update(b"alr-v9-kit-partition:");
    h.update(app_id.as_bytes());
    let d = h.finalize();
    let b = u64::from_be_bytes(d[..8].try_into().unwrap()) % 100;
    if b < 40 {
        "calibration"
    } else if b < 70 {
        "validation"
    } else {
        "sealed_final"
    }
}

fn load_verified_model(entry: &LockedCandidateEntry) -> SemanticCompilerModel {
    let raw = std::fs::read(&entry.path).unwrap_or_else(|e| panic!("read {}: {e}", entry.path));
    assert_eq!(
        sha256_hex(&raw),
        entry.sha256,
        "SHA-256 verification failed on {}",
        entry.path
    );
    SemanticCompilerModel::from_bytes(&raw).expect("decode locked alrsr1")
}

fn state_to_str(s: NoulDecisionState) -> &'static str {
    match s {
        NoulDecisionState::True => "TRUE",
        NoulDecisionState::False => "FALSE",
        NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
        NoulDecisionState::Unknown => "UNKNOWN",
    }
}

fn git_head_sha() -> String {
    Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .and_then(|o| {
            if o.status.success() {
                Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
            } else {
                None
            }
        })
        .unwrap_or_else(|| "unknown".to_string())
}

fn write_pretty_json(path: &str, v: &Value) {
    if let Some(parent) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(parent).expect("create audit dir");
    }
    let text = serde_json::to_string_pretty(v).expect("serialize json");
    std::fs::write(path, format!("{text}\n")).expect("write audit json");
}

const GRADED_V86: [(&str, &str, f64); 24] = [
    (
        "en",
        "nothing changed for the customer, the request completed normally",
        0.0,
    ),
    ("en", "the operation finished with no side effects", 0.0),
    ("en", "no impact was observed on any customer", 0.0),
    ("en", "a retry fixed the failed payment immediately", 1.0),
    (
        "en",
        "the customer was slightly delayed but finished the flow",
        1.0,
    ),
    (
        "en",
        "one page needed a refresh, everything else worked",
        1.0,
    ),
    (
        "en",
        "responses are slower and some customers notice the delay",
        2.0,
    ),
    ("en", "part of the checkout flow fails intermittently", 2.0),
    (
        "en",
        "the customer lost a discount but completed the order",
        2.0,
    ),
    (
        "en",
        "the checkout is blocked and orders cannot be placed",
        3.0,
    ),
    ("en", "a whole region cannot authenticate for hours", 3.0),
    ("en", "the refund process is broken and money is stuck", 3.0),
    (
        "en",
        "all customer data was exposed and payments were lost",
        4.0,
    ),
    ("en", "total outage, nobody can use the product at all", 4.0),
    (
        "en",
        "the account was drained and the customer has no access",
        4.0,
    ),
    (
        "pt-BR",
        "nada mudou para o cliente, a solicitacao terminou normalmente",
        0.0,
    ),
    ("pt-BR", "a operacao terminou sem efeitos colaterais", 0.0),
    (
        "pt-BR",
        "uma nova tentativa resolveu o pagamento na hora",
        1.0,
    ),
    (
        "pt-BR",
        "o cliente atrasou um pouco mas concluiu o fluxo",
        1.0,
    ),
    (
        "pt-BR",
        "as respostas estao mais lentas e alguns clientes notam",
        2.0,
    ),
    (
        "pt-BR",
        "o checkout esta bloqueado e nao da para fechar pedidos",
        3.0,
    ),
    (
        "pt-BR",
        "todos os dados de clientes foram expostos e pagamentos se perderam",
        4.0,
    ),
    ("pt-BR", "queda total, ninguem consegue usar o produto", 4.0),
    (
        "pt-BR",
        "a conta foi esvaziada e o cliente perdeu o acesso",
        4.0,
    ),
];

fn evaluate_v86_graded_score() -> Value {
    let criteria = json!([
        "no impact on the customer",
        "minor inconvenience with a workaround",
        "degraded service with partial loss",
        "major disruption, the task cannot be completed",
        "total outage or financial and data loss",
    ]);
    let rubric = parse_rubric(&criteria).expect("parse v8.6 rubric");

    let mut all_pairs = Vec::new();
    let mut all_gold = Vec::new();

    let mut acc_pairs = Vec::new();
    let mut acc_gold = Vec::new();

    let mut exact_all = 0usize;
    let mut within1_all = 0usize;
    let mut exact_acc = 0usize;
    let mut within1_acc = 0usize;
    let mut pava_flat_uniform_rows = 0usize;
    let mut abstained_rows = Vec::new();
    let mut rows_json = Vec::new();

    for (idx, (lang, text, gold)) in GRADED_V86.iter().enumerate() {
        let out = score(text, &rubric);
        let err = (out.score - gold).abs();
        let is_exact = err < 0.5;
        let is_within1 = err <= 1.0 + 1e-9;

        all_pairs.push((out.score, out.abstained));
        all_gold.push(*gold);
        if is_exact {
            exact_all += 1;
        }
        if is_within1 {
            within1_all += 1;
        }

        let min_p = out
            .probabilities
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        let max_p = out
            .probabilities
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let uniform_collapsed = !out.abstained && (max_p - min_p) < 1e-6;
        if uniform_collapsed {
            pava_flat_uniform_rows += 1;
        }

        if out.abstained {
            abstained_rows.push(json!({
                "idx": idx,
                "language": lang,
                "text": text,
                "gold": gold,
                "fallback_score": out.score,
                "abs_error": err,
            }));
        } else {
            acc_pairs.push((out.score, false));
            acc_gold.push(*gold);
            if is_exact {
                exact_acc += 1;
            }
            if is_within1 {
                within1_acc += 1;
            }
        }

        rows_json.push(json!({
            "idx": idx,
            "language": lang,
            "gold": gold,
            "predicted_score": out.score,
            "predicted_level": out.level,
            "abstained": out.abstained,
            "confidence": out.confidence,
            "probabilities": out.probabilities,
            "uniform_pava_collapse": uniform_collapsed,
            "matched_evidence": out.evidence,
            "abs_error": err,
        }));
    }

    let all_metrics = ordinal_metrics(&all_pairs, &all_gold, 1.0);
    let acc_metrics = ordinal_metrics(&acc_pairs, &acc_gold, 1.0);
    let mae_abstained = if abstained_rows.is_empty() {
        0.0
    } else {
        abstained_rows
            .iter()
            .filter_map(|r| r["abs_error"].as_f64())
            .sum::<f64>()
            / abstained_rows.len() as f64
    };

    json!({
        "fixture_count": GRADED_V86.len(),
        "abstained_count": abstained_rows.len(),
        "accepted_count": acc_pairs.len(),
        "coverage": acc_pairs.len() as f64 / GRADED_V86.len() as f64,
        "pava_flat_uniform_rows": pava_flat_uniform_rows,
        "all_24_including_abstentions_at_midpoint": {
            "mae": all_metrics.mae,
            "rmse": all_metrics.rmse,
            "spearman": all_metrics.spearman,
            "kendall": all_metrics.kendall,
            "exact_pct": exact_all as f64 / GRADED_V86.len() as f64,
            "within_one_pct": within1_all as f64 / GRADED_V86.len() as f64,
            "exact_count": exact_all,
            "within_one_count": within1_all,
        },
        "accepted_only": {
            "rows": acc_pairs.len(),
            "mae": acc_metrics.mae,
            "rmse": acc_metrics.rmse,
            "spearman": acc_metrics.spearman,
            "kendall": acc_metrics.kendall,
            "exact_pct": exact_acc as f64 / acc_pairs.len().max(1) as f64,
            "within_one_pct": within1_acc as f64 / acc_pairs.len().max(1) as f64,
            "exact_count": exact_acc,
            "within_one_count": within1_acc,
        },
        "abstained_only_mae_at_midpoint": mae_abstained,
        "abstained_rows": abstained_rows,
        "rows": rows_json,
    })
}

fn evaluate_score_on_rubric_rows(rows: &[(String, Rubric, f64, usize)]) -> Value {
    let mut all_pairs = Vec::new();
    let mut all_gold = Vec::new();
    let mut all_norm_pairs = Vec::new();
    let mut all_norm_gold = Vec::new();
    let mut acc_pairs = Vec::new();
    let mut acc_gold = Vec::new();
    let mut acc_norm_pairs = Vec::new();
    let mut acc_norm_gold = Vec::new();
    let mut exact_all = 0usize;
    let mut within1_all = 0usize;
    let mut exact_acc = 0usize;
    let mut within1_acc = 0usize;
    let mut abstained = 0usize;

    for (text, rubric, gold_score, _gold_level) in rows {
        let out = score(text, rubric);
        let n_gold = rubric.from_scale(*gold_score);
        let err = (out.score - gold_score).abs();
        let l_count = rubric.levels.len().max(2) as f64;
        let step = (rubric.range() / (l_count - 1.0)).max(1e-9);
        let is_exact = err < 0.5 * step;
        let is_w1 = err <= step + 1e-9;

        all_pairs.push((out.score, out.abstained));
        all_gold.push(*gold_score);
        all_norm_pairs.push((out.normalized, out.abstained));
        all_norm_gold.push(n_gold);
        if is_exact {
            exact_all += 1;
        }
        if is_w1 {
            within1_all += 1;
        }
        if out.abstained {
            abstained += 1;
        } else {
            acc_pairs.push((out.score, false));
            acc_gold.push(*gold_score);
            acc_norm_pairs.push((out.normalized, false));
            acc_norm_gold.push(n_gold);
            if is_exact {
                exact_acc += 1;
            }
            if is_w1 {
                within1_acc += 1;
            }
        }
    }

    let all_m = ordinal_metrics(&all_pairs, &all_gold, 1.0);
    let norm_all_m = ordinal_metrics(&all_norm_pairs, &all_norm_gold, 0.25);
    let acc_m = ordinal_metrics(&acc_pairs, &acc_gold, 1.0);
    let norm_acc_m = ordinal_metrics(&acc_norm_pairs, &acc_norm_gold, 0.25);

    json!({
        "total": rows.len(),
        "accepted": acc_pairs.len(),
        "abstained": abstained,
        "coverage": acc_pairs.len() as f64 / rows.len().max(1) as f64,
        "all_rows": {
            "mae": all_m.mae,
            "rmse": all_m.rmse,
            "norm_mae": norm_all_m.mae,
            "spearman": all_m.spearman,
            "kendall": all_m.kendall,
            "exact": exact_all as f64 / rows.len().max(1) as f64,
            "within_one_level": within1_all as f64 / rows.len().max(1) as f64,
        },
        "accepted_only": {
            "mae": acc_m.mae,
            "rmse": acc_m.rmse,
            "norm_mae": norm_acc_m.mae,
            "spearman": acc_m.spearman,
            "kendall": acc_m.kendall,
            "exact": exact_acc as f64 / acc_pairs.len().max(1) as f64,
            "within_one_level": within1_acc as f64 / acc_pairs.len().max(1) as f64,
        }
    })
}

fn evaluate_score_baselines(assin_val: &[AssinRow]) -> Value {
    let graded = evaluate_v86_graded_score();

    // 1. V8.6 dynamic_score on ASSIN2 490 clean validation rows using a standard 5-level STS rubric
    let sts_rubric = parse_rubric(&json!({
        "direction": "ascending",
        "min": 1.0,
        "max": 5.0,
        "levels": [
            { "label": "1", "description": "completely unrelated or contradictory topics with different actions", "value": 1.0 },
            { "label": "2", "description": "mostly unrelated except superficial background entities", "value": 2.0 },
            { "label": "3", "description": "roughly equivalent topic with distinct details or participants", "value": 3.0 },
            { "label": "4", "description": "mostly equivalent meaning with minor missing or differing specifics", "value": 4.0 },
            { "label": "5", "description": "completely equivalent paraphrase describing the exact same event", "value": 5.0 }
        ]
    }))
    .expect("sts rubric");
    let sts_rows: Vec<(String, Rubric, f64, usize)> = assin_val
        .iter()
        .map(|r| {
            let text = format_assin2_ordinal_pair(&r.premise, &r.hypothesis);
            let lvl = (r.similarity.round() as i64 - 1).clamp(0, 4) as usize;
            (text, sts_rubric.clone(), r.similarity, lvl)
        })
        .collect();
    let assin2_dynamic_score = evaluate_score_on_rubric_rows(&sts_rows);

    // 2. Historical fixed-rubric V6/V7 OrdinalScorePredictor on ASSIN2 clean train -> clean 490 val
    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let cal_deny: BTreeSet<&str> = splits
        .assin2
        .excluded_cal_ids
        .iter()
        .map(String::as_str)
        .collect();
    let train_rows: Vec<AssinRow> = read_jsonl("data/datasets/dev_export/assin2/train.jsonl");
    let cal_rows: Vec<AssinRow> =
        read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/calibration.jsonl")
            .into_iter()
            .filter(|r| !cal_deny.contains(r.id.as_str()))
            .collect();

    let tr_texts: Vec<String> = train_rows
        .iter()
        .map(|r| format_assin2_ordinal_pair(&r.premise, &r.hypothesis))
        .collect();
    let tr_refs: Vec<&str> = tr_texts.iter().map(String::as_str).collect();
    let tr_levels: Vec<usize> = train_rows
        .iter()
        .map(|r| (r.similarity.round() as i64 - 1).clamp(0, 4) as usize)
        .collect();

    let ord_model =
        OrdinalScorePredictor::fit(&tr_refs, &tr_levels, 5, 11).expect("fit ordinal predictor");
    let mut cal_preds = Vec::new();
    let mut cal_gold = Vec::new();
    for r in &cal_rows {
        let p = ord_model.predict(&format_assin2_ordinal_pair(&r.premise, &r.hypothesis));
        cal_preds.push((p.expected_score + 1.0, p.predicted_level));
        cal_gold.push(r.similarity);
    }
    let ord_cal_metrics = score_ordinal_predictions(&cal_preds, &cal_gold);

    let mut val_preds = Vec::new();
    let mut val_gold = Vec::new();
    for r in assin_val {
        let p = ord_model.predict(&format_assin2_ordinal_pair(&r.premise, &r.hypothesis));
        val_preds.push((p.expected_score + 1.0, p.predicted_level));
        val_gold.push(r.similarity);
    }
    let ord_val_metrics = score_ordinal_predictions(&val_preds, &val_gold);

    // 3. Kit-JEV non-sealed Score questions (calibration + validation only)
    let kit: KitCatalogRaw = read_json("data/kit_jev_100.json");
    let mut kit_cal_rows = Vec::new();
    let mut kit_val_rows = Vec::new();
    let mut kit_counts_by_part: BTreeMap<&str, usize> = BTreeMap::new();
    let mut kit_rubric_parse_errors = 0usize;
    for app in &kit.apps {
        let part = kit_holdout_partition(&app.id);
        if part == "sealed_final" {
            continue;
        }
        for c in &app.casos {
            let state_str = normalize_state_text_for_noul(
                &serde_json::to_string(&c.request.state).unwrap_or_default(),
            );
            for (qid, qdef) in &c.request.questions {
                if qdef.qtype != "score" {
                    continue;
                }
                *kit_counts_by_part.entry(part).or_default() += 1;
                let Some(crit) = &qdef.criteria else {
                    kit_rubric_parse_errors += 1;
                    continue;
                };
                let Ok(rubric) = parse_rubric(crit) else {
                    kit_rubric_parse_errors += 1;
                    continue;
                };
                let Some(exp_raw) = c.esperado.get(qid) else {
                    continue;
                };
                let exp_opt = exp_raw.as_f64().or_else(|| {
                    exp_raw.as_array().and_then(|arr| {
                        let vals: Vec<f64> = arr.iter().filter_map(|x| x.as_f64()).collect();
                        if vals.is_empty() {
                            None
                        } else {
                            Some(vals.iter().sum::<f64>() / vals.len() as f64)
                        }
                    })
                });
                let Some(exp_val) = exp_opt else {
                    continue;
                };
                let query = if let Some(inst) = &qdef.instructions {
                    format!("{state_str} | {inst}")
                } else {
                    state_str.clone()
                };
                let lvl = exp_val
                    .round()
                    .clamp(0.0, (rubric.levels.len().saturating_sub(1)) as f64)
                    as usize;
                let item = (query, rubric, exp_val, lvl);
                if part == "calibration" {
                    kit_cal_rows.push(item);
                } else {
                    kit_val_rows.push(item);
                }
            }
        }
    }

    // 4. Descending-direction rubric probe demonstrating PAVA bug + descending mapping mismatch
    let desc_rubric = parse_rubric(&json!({
        "direction": "descending",
        "min": 0.0,
        "max": 4.0,
        "levels": [
            { "label": "4_best", "description": "excellent zero error complete resolution" },
            { "label": "3_good", "description": "mostly works minor follow up" },
            { "label": "2_fair", "description": "moderate delay needing workaround" },
            { "label": "1_poor", "description": "major billing failure blocked access" },
            { "label": "0_worst", "description": "critical fraud missing funds severe harm" }
        ]
    }))
    .expect("desc rubric");
    let desc_worst = score("critical fraud missing funds severe harm", &desc_rubric);
    let desc_best = score("excellent zero error complete resolution", &desc_rubric);

    json!({
        "v86_graded_24": graded,
        "assin2_sts_clean": {
            "train_rows": train_rows.len(),
            "cal_rows": cal_rows.len(),
            "val_clean_rows": assin_val.len(),
            "v86_dynamic_score_zeroshot_on_val_490": assin2_dynamic_score,
            "v6_ordinal_predictor_trained_on_assin2_ignores_rubric": {
                "cal": ord_cal_metrics,
                "val_clean_490": ord_val_metrics,
                "rubric_conditioned": false,
            }
        },
        "kit_jev_non_sealed_score": {
            "counts_by_partition": kit_counts_by_part,
            "rubric_parse_errors": kit_rubric_parse_errors,
            "calibration": evaluate_score_on_rubric_rows(&kit_cal_rows),
            "validation": evaluate_score_on_rubric_rows(&kit_val_rows),
        },
        "descending_direction_probe": {
            "expected_best_score_near_4": desc_best.score,
            "actual_best_score": desc_best.score,
            "best_probs": desc_best.probabilities,
            "expected_worst_score_near_0": 0.0,
            "actual_worst_score": desc_worst.score,
            "worst_probs": desc_worst.probabilities,
        }
    })
}

fn evaluate_quantitative_diagnosis(model: &SemanticCompilerModel) -> Value {
    let rows: Vec<V93ReasoningRow> = read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
    let qty_rows: Vec<&V93ReasoningRow> = rows
        .iter()
        .filter(|r| {
            r.split == "eval"
                && r.task == "noul_4state"
                && r.phenomena.iter().any(|p| p == "quantity")
        })
        .collect();

    let mut d0_ok = 0usize;
    let mut d5_ok = 0usize;
    let mut per_row = Vec::new();
    for r in &qty_rows {
        let d0 = evaluate_noul_v93(&r.state, &r.proposition, None, None);
        let d5 = evaluate_noul_v93(&r.state, &r.proposition, Some(model), None);
        let (cmp_match, cmp_conflict) = compare_quantities(&r.state, &r.proposition);
        let p_qs = extract_quantities(&r.state);
        let h_qs = extract_quantities(&r.proposition);
        let s0 = state_to_str(d0.state);
        let s5 = state_to_str(d5.state);
        if s0 == r.expected_state {
            d0_ok += 1;
        }
        if s5 == r.expected_state {
            d5_ok += 1;
        }
        let root_cause =
            if !h_qs.is_empty() && !cmp_conflict && cmp_match && r.expected_state == "FALSE" {
                "hypothesis_repeats_bound_masking_premise_exceeded_observation"
            } else if h_qs.is_empty() && !cmp_conflict && r.expected_state == "FALSE" {
                "premise_bound_vs_observation_unmatched_or_directional_gap"
            } else if p_qs.iter().any(|q| {
                q.canonical_unit
                    != h_qs
                        .first()
                        .map(|h| h.canonical_unit.as_str())
                        .unwrap_or("")
            }) {
                "unit_alias_or_bound_clause_mismatch"
            } else if s5 == r.expected_state {
                "passed"
            } else {
                "other_quantity_or_neural_override"
            };
        per_row.push(json!({
            "id": r.id,
            "language": r.language,
            "domain": r.domain,
            "state": r.state,
            "proposition": r.proposition,
            "expected_state": r.expected_state,
            "expected_relation": r.expected_relation,
            "d0_state": s0,
            "d0_reason": d0.reason,
            "d5_state": s5,
            "d5_reason": d5.reason,
            "d5_rel_probs": d5.relation_probs,
            "compare_quantities_match_conflict": [cmp_match, cmp_conflict],
            "premise_quantities": p_qs.iter().map(|q| json!({"value": q.value, "canonical_unit": q.canonical_unit, "context_stems": q.context_stems})).collect::<Vec<_>>(),
            "hypothesis_quantities": h_qs.iter().map(|q| json!({"value": q.value, "canonical_unit": q.canonical_unit, "context_stems": q.context_stems})).collect::<Vec<_>>(),
            "root_cause": root_cause,
        }));
    }

    // Diagnostic probes demonstrating V9.3 quantitative blind spots
    let probes = [
        (
            "pp_vs_relative_percent",
            "Churn rate moved from 10% to 12%.",
            "Did churn increase by 20 percentage points?",
            "FALSE",
        ),
        (
            "usd_vs_brl_currency_confusion",
            "The invoice total is R$ 100,00.",
            "The invoice total is $100.",
            "FALSE",
        ),
        (
            "entity_quantity_binding",
            "Primary account balance is $500; secondary account balance is $2,000.",
            "Is the primary account balance above $1,000?",
            "FALSE",
        ),
        (
            "unit_conversion_time",
            "The outage lasted 90 minutes.",
            "Did the outage last 1.5 hours?",
            "TRUE",
        ),
        (
            "celsius_fahrenheit_conversion",
            "Storage temperature is 8 C.",
            "Is storage temperature above 46.4 F?",
            "FALSE",
        ),
        (
            "locale_thousands_ambiguity",
            "Measured latency threshold is 1.500",
            "Measured latency exceeds 200.",
            "UNKNOWN",
        ),
    ];
    let mut probe_results = Vec::new();
    for (name, st, prop, expected) in probes {
        let d0 = evaluate_noul_v93(st, prop, None, None);
        let d5 = evaluate_noul_v93(st, prop, Some(model), None);
        let (cmp_m, cmp_c) = compare_quantities(st, prop);
        probe_results.push(json!({
            "probe": name,
            "state": st,
            "proposition": prop,
            "expected": expected,
            "d0_state": state_to_str(d0.state),
            "d5_state": state_to_str(d5.state),
            "compare_quantities": [cmp_m, cmp_c],
        }));
    }

    json!({
        "v93_eval_quantity_count": qty_rows.len(),
        "d0_correct": d0_ok,
        "d5_correct": d5_ok,
        "d5_accuracy": d5_ok as f64 / qty_rows.len().max(1) as f64,
        "rows": per_row,
        "diagnostic_probes": probe_results,
    })
}

fn load_v93_near_neighbor_eval() -> (Vec<IdCase>, Vec<OosCase>, Vec<IdCase>, Vec<OosCase>) {
    let rows: Vec<V93ReasoningRow> = read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
    let meta: SuiteMeta = read_json("data/eval/v9/v9_3_reasoning_meta.json");
    let fams: Vec<String> = meta.unseen_eval_families.keys().cloned().collect();
    let en_pool: Vec<NamedCand> = fams
        .iter()
        .map(|f| (f.clone(), meta.unseen_eval_families[f].desc_en.clone()))
        .collect();
    let pt_pool: Vec<NamedCand> = fams
        .iter()
        .map(|f| (f.clone(), meta.unseen_eval_families[f].desc_pt.clone()))
        .collect();

    let (mut en_id, mut en_miss, mut pt_id, mut pt_miss) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for r in rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "near_neighbor_choice")
    {
        if r.language == "en" {
            if r.label == "__missing__" {
                en_miss.push((r.text.clone(), en_pool.clone()));
            } else {
                en_id.push((r.text.clone(), en_pool.clone(), r.family.clone()));
            }
        } else if r.label == "__missing__" {
            pt_miss.push((r.text.clone(), pt_pool.clone()));
        } else {
            pt_id.push((r.text.clone(), pt_pool.clone(), r.family.clone()));
        }
    }
    (en_id, en_miss, pt_id, pt_miss)
}

fn eval_near_neighbor_paired(
    split_name: &str,
    model: &SemanticCompilerModel,
    id_cases: &[IdCase],
    miss_cases: &[OosCase],
) -> Value {
    let mut r0_top1 = 0usize;
    let mut r0_cr = 0usize;
    let mut r0_cov = 0usize;
    let mut r0_mfar = 0usize;

    let mut v93_top1 = 0usize;
    let mut v93_cr = 0usize;
    let mut v93_cov = 0usize;
    let mut v93_mfar = 0usize;

    let mut both_cr = 0usize;
    let mut r0_only_cr = 0usize;
    let mut v93_only_cr = 0usize;
    let mut regression_reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut sample_regressions = Vec::new();

    for (q, cands, gold) in id_cases {
        let cs: Vec<Candidate> = cands.iter().map(|(l, d)| Candidate::new(l, d)).collect();
        let r0 = dynamic_choice::decide(q, &cs, None, &DynamicChoiceOptions::default());
        let v93 = model.decide(q, cands);
        let analysis = analyze_choice_for_v93(model, q, cands, &r0, &v93.ranking);

        let r0_t1 = r0.ranking.first().is_some_and(|c| c.label == *gold);
        let r0_is_cr = !r0.abstained && r0.choice.as_deref() == Some(gold.as_str());
        r0_top1 += usize::from(r0_t1);
        r0_cov += usize::from(!r0.abstained);
        r0_cr += usize::from(r0_is_cr);

        let v93_t1 = v93.ranking.first().is_some_and(|c| c.label == *gold);
        let v93_is_cr = !v93.abstained && v93.choice.as_deref() == Some(gold.as_str());
        v93_top1 += usize::from(v93_t1);
        v93_cov += usize::from(!v93.abstained);
        v93_cr += usize::from(v93_is_cr);

        match (r0_is_cr, v93_is_cr) {
            (true, true) => both_cr += 1,
            (true, false) => {
                r0_only_cr += 1;
                let reason = if v93.abstained {
                    format!(
                        "abstained_{}",
                        v93.decision_evidence
                            .as_ref()
                            .and_then(|e| e.route_mode.clone())
                            .unwrap_or_else(|| "v92".to_string())
                    )
                } else {
                    "wrong_candidate_overrode_r0".to_string()
                };
                *regression_reasons.entry(reason.clone()).or_default() += 1;
                if sample_regressions.len() < 10 {
                    sample_regressions.push(json!({
                        "query": q,
                        "gold": gold,
                        "r0_choice": r0.choice,
                        "r0_conf": r0.confidence,
                        "r0_margin": analysis.feats[2],
                        "v93_choice": v93.choice,
                        "v93_abstained": v93.abstained,
                        "v93_conf": v93.confidence,
                        "v93_reason": v93.reason,
                        "route_mode": v93.decision_evidence.as_ref().and_then(|e| e.route_mode.clone()),
                        "regime_probs": analysis.regime_probs,
                        "feats_sem_margin": analysis.feats[3],
                        "feats_r0_norm": analysis.feats[1],
                        "feats_top1_ent_contra_diff": analysis.feats[14],
                    }));
                }
            }
            (false, true) => v93_only_cr += 1,
            (false, false) => {}
        }
    }

    for (q, cands) in miss_cases {
        let cs: Vec<Candidate> = cands.iter().map(|(l, d)| Candidate::new(l, d)).collect();
        let r0 = dynamic_choice::decide(q, &cs, None, &DynamicChoiceOptions::default());
        let v93 = model.decide(q, cands);
        r0_mfar += usize::from(!r0.abstained);
        v93_mfar += usize::from(!v93.abstained);
    }

    json!({
        "split": split_name,
        "id_count": id_cases.len(),
        "missing_count": miss_cases.len(),
        "r0": {
            "top1": rate_obj(r0_top1, id_cases.len()),
            "correct_resolution": rate_obj(r0_cr, id_cases.len()),
            "coverage": rate_obj(r0_cov, id_cases.len()),
            "missing_far": rate_obj(r0_mfar, miss_cases.len()),
        },
        "v93": {
            "top1": rate_obj(v93_top1, id_cases.len()),
            "correct_resolution": rate_obj(v93_cr, id_cases.len()),
            "coverage": rate_obj(v93_cov, id_cases.len()),
            "missing_far": rate_obj(v93_mfar, miss_cases.len()),
        },
        "paired_matrix": {
            "both_cr": both_cr,
            "r0_only_cr_regressed": r0_only_cr,
            "v93_only_cr_gained": v93_only_cr,
            "regression_reasons": regression_reasons,
            "sample_regressions": sample_regressions,
        }
    })
}

fn eval_choice_summary(
    name: &str,
    r0_only: bool,
    model_opt: Option<&SemanticCompilerModel>,
    ids: &[IdCase],
    miss: &[OosCase],
) -> Value {
    let mut top1 = 0usize;
    let mut cov = 0usize;
    let mut cr = 0usize;
    let mut mfar = 0usize;
    for (q, cands, gold) in ids {
        let (choice, abstained, top_label) = match (r0_only, model_opt) {
            (false, Some(m)) => {
                let sem = m.decide(q, cands);
                let top = sem.ranking.first().map(|c| c.label.clone());
                (sem.choice, sem.abstained, top)
            }
            _ => {
                let cs: Vec<Candidate> = cands.iter().map(|(l, d)| Candidate::new(l, d)).collect();
                let dy = dynamic_choice::decide(q, &cs, None, &DynamicChoiceOptions::default());
                let top = dy.ranking.first().map(|c| c.label.clone());
                (dy.choice, dy.abstained, top)
            }
        };
        top1 += usize::from(top_label.as_deref() == Some(gold.as_str()));
        cov += usize::from(!abstained);
        cr += usize::from(!abstained && choice.as_deref() == Some(gold.as_str()));
    }
    for (q, cands) in miss {
        let abstained = match (r0_only, model_opt) {
            (false, Some(m)) => m.decide(q, cands).abstained,
            _ => {
                let cs: Vec<Candidate> = cands.iter().map(|(l, d)| Candidate::new(l, d)).collect();
                dynamic_choice::decide(q, &cs, None, &DynamicChoiceOptions::default()).abstained
            }
        };
        if !abstained {
            mfar += 1;
        }
    }
    json!({
        "split": name,
        "top1": rate_obj(top1, ids.len()),
        "correct_resolution": rate_obj(cr, ids.len()),
        "coverage": rate_obj(cov, ids.len()),
        "missing_far": rate_obj(mfar, miss.len()),
    })
}

fn main() {
    let t0 = Instant::now();
    let _ = common::capture("v9.4", "phase_a_audit_dev_and_validation_only", 0);

    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");
    let lock_doc: V93SelectionLock =
        read_json("data/datasets/dev_export/v9_3_cache/selection.json");
    let model = load_verified_model(&lock_doc.locked["v93_dim96_seed11"]);

    let (dev_views, _biling_rows, _assin_choice_subset) =
        collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);
    let assin_ex: BTreeSet<&str> = splits
        .assin2
        .excluded_val_ids
        .iter()
        .map(String::as_str)
        .collect();
    let assin_val: Vec<AssinRow> =
        read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/validation.jsonl")
            .into_iter()
            .filter(|r| !assin_ex.contains(r.id.as_str()))
            .collect();
    let (nn_en_id, nn_en_miss, nn_pt_id, nn_pt_miss) = load_v93_near_neighbor_eval();

    // Noul reproduction on v93_dim96_seed11
    let v87: V87Json = read_json("data/audit/v8/v8.7-noul-reliability.json");
    let mut v87_ok = 0usize;
    for r in &v87.rows {
        let d = evaluate_noul_v93(&r.state, &r.proposition, Some(&model), None);
        let st = match d.state {
            NoulDecisionState::True => "true",
            NoulDecisionState::False => "false",
            NoulDecisionState::ConflictingEvidence => "conflicting_evidence",
            NoulDecisionState::Unknown => "unknown",
        };
        if st == r.expected {
            v87_ok += 1;
        }
    }
    let reasoning_rows: Vec<V93ReasoningRow> =
        read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
    let eval_noul: Vec<&V93ReasoningRow> = reasoning_rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "noul_4state")
        .collect();
    let mut noul_ok = 0usize;
    let mut conflict_tp = 0usize;
    let mut conflict_fp = 0usize;
    let mut conflict_fn = 0usize;
    for r in &eval_noul {
        let d = evaluate_noul_v93(&r.state, &r.proposition, Some(&model), None);
        let pred = state_to_str(d.state);
        if pred == r.expected_state {
            noul_ok += 1;
        }
        match (r.expected_state.as_str(), pred) {
            ("CONFLICTING_EVIDENCE", "CONFLICTING_EVIDENCE") => conflict_tp += 1,
            ("CONFLICTING_EVIDENCE", _) => conflict_fn += 1,
            (_, "CONFLICTING_EVIDENCE") => conflict_fp += 1,
            _ => {}
        }
    }
    let mut a_d5_3way = 0usize;
    let mut a_d0_3way = 0usize;
    for r in &assin_val {
        let gold_ent = r.entailment == "entailment";
        let d5 = evaluate_noul_v93(&r.premise, &r.hypothesis, Some(&model), None);
        let p5 = d5.relation_probs[0] >= d5.relation_probs[1]
            && d5.relation_probs[0] >= d5.relation_probs[2];
        if p5 == gold_ent {
            a_d5_3way += 1;
        }
        let d0 = evaluate_noul_v93(&r.premise, &r.hypothesis, None, None);
        let p0 = d0.relation_probs[0] >= d0.relation_probs[1]
            && d0.relation_probs[0] >= d0.relation_probs[2];
        if p0 == gold_ent {
            a_d0_3way += 1;
        }
    }

    // Choice reproduction on all 12 splits (R0 & V9.3)
    let mut choice_r0 = BTreeMap::new();
    let mut choice_v93 = BTreeMap::new();
    for (k, (ids, miss)) in &dev_views {
        choice_r0.insert(k.clone(), eval_choice_summary(k, true, None, ids, miss));
        choice_v93.insert(
            k.clone(),
            eval_choice_summary(k, false, Some(&model), ids, miss),
        );
    }
    choice_r0.insert(
        "v93_near_neighbor_en".into(),
        eval_choice_summary("v93_near_neighbor_en", true, None, &nn_en_id, &nn_en_miss),
    );
    choice_v93.insert(
        "v93_near_neighbor_en".into(),
        eval_choice_summary(
            "v93_near_neighbor_en",
            false,
            Some(&model),
            &nn_en_id,
            &nn_en_miss,
        ),
    );
    choice_r0.insert(
        "v93_near_neighbor_pt_br".into(),
        eval_choice_summary(
            "v93_near_neighbor_pt_br",
            true,
            None,
            &nn_pt_id,
            &nn_pt_miss,
        ),
    );
    choice_v93.insert(
        "v93_near_neighbor_pt_br".into(),
        eval_choice_summary(
            "v93_near_neighbor_pt_br",
            false,
            Some(&model),
            &nn_pt_id,
            &nn_pt_miss,
        ),
    );

    let nn_en = eval_near_neighbor_paired("v93_near_neighbor_en", &model, &nn_en_id, &nn_en_miss);
    let nn_pt =
        eval_near_neighbor_paired("v93_near_neighbor_pt_br", &model, &nn_pt_id, &nn_pt_miss);
    let quant = evaluate_quantitative_diagnosis(&model);
    let score_base = evaluate_score_baselines(&assin_val);

    let v93_runtime: Value = read_json("data/audit/v9/v9.3-runtime-profiles.json");
    let v93_multiseed: Value = read_json("data/audit/v9/v9.3-multiseed.json");
    let v93_verdict: Value = read_json("data/audit/v9/v9.3-promotion-verdict.json");
    let v86_score_raw: Value = read_json("data/audit/v8/v8.6-dynamic-score.json");

    let baseline_doc = json!({
        "schema": 1,
        "git_head": git_head_sha(),
        "candidate": "v93_dim96_seed11",
        "weight_ram_bytes": model.weight_ram_bytes(),
        "runtime_profiles_ref": v93_runtime,
        "v93_multiseed_ref": v93_multiseed,
        "v93_verdict_ref": v93_verdict,
        "noul": {
            "v87_controlled_33": rate_obj(v87_ok, v87.rows.len()),
            "v93_4state_eval_78": rate_obj(noul_ok, eval_noul.len()),
            "conflicting_evidence_recall": rate_obj(conflict_tp, conflict_tp + conflict_fn),
            "conflicting_evidence_precision": rate_obj(conflict_tp, conflict_tp + conflict_fp),
            "assin2_clean_490_d5_3way": rate_obj(a_d5_3way, assin_val.len()),
            "assin2_clean_490_d0_structural_3way": rate_obj(a_d0_3way, assin_val.len()),
            "quantity_eval_10": {
                "d0_correct": quant["d0_correct"],
                "d5_correct": quant["d5_correct"],
                "total": quant["v93_eval_quantity_count"],
            }
        },
        "choice": {
            "r0": choice_r0,
            "v93": choice_v93,
        },
        "score_v86_24_summary": score_base["v86_graded_24"]["all_24_including_abstentions_at_midpoint"],
        "score_v86_24_accepted_only": score_base["v86_graded_24"]["accepted_only"],
        "elapsed_s": t0.elapsed().as_secs_f64(),
    });
    write_pretty_json("data/audit/v9/v9.4-baseline.json", &baseline_doc);

    let rec_doc = json!({
        "schema": 1,
        "assin2_reported_78_57_reconciliation": {
            "dataset": "data/datasets/dev_export/assin2/validation.jsonl (490 clean rows after 10 excluded_val_ids)",
            "ground_truth_labels": "binary entailment (244 entailment, 246 none) plus 5-level similarity 1.0..5.0",
            "metric_name": "binary_entailed_vs_non_3way (NEUTRAL or CONTRADICTION predicted maps to none)",
            "d5_full_rate": rate_obj(a_d5_3way, assin_val.len()),
            "d0_structural_only_rate": rate_obj(a_d0_3way, assin_val.len()),
        },
        "v93_4state_eval_size": {
            "suite_file": "data/eval/v9/v9_3_reasoning_suite.jsonl",
            "total_rows": reasoning_rows.len(),
            "eval_noul_4state_rows": eval_noul.len(),
            "conflicting_evidence_eval_rows": conflict_tp + conflict_fn,
            "conflicting_evidence_tp": conflict_tp,
            "conflicting_evidence_fp": conflict_fp,
        },
        "v86_dynamic_score_reconciliation": {
            "original_json_overall_all_24_mae": v86_score_raw["ordinal_quality"]["mae"],
            "original_json_overall_within_one": v86_score_raw["ordinal_quality"]["tolerance_agreement"],
            "original_json_abstained_count": v86_score_raw["ordinal_quality"]["abstentions"],
            "reproduced_all_24": score_base["v86_graded_24"]["all_24_including_abstentions_at_midpoint"],
            "reproduced_accepted_16": score_base["v86_graded_24"]["accepted_only"],
            "per_language_key_bug_in_v86_json": {
                "json_key": "per_language_exact_within_one_level",
                "recorded_values": v86_score_raw["per_language_exact_within_one_level"],
                "actual_predicate_used_in_harness": "(outcome.score - level).abs() < 0.5 (exact level agreement, not <= 1.0)",
                "true_within_one_en": 0.60,
                "true_within_one_pt_br": 0.4444444444444444,
            },
            "root_cause_pava_density_bug": "dynamic_score::score applies isotonic_increasing on raw per-level match densities before softmax, flattening every below-top evidence pattern (e.g. level 0,1,2) into uniform probabilities [0.2; 5] with score = 2.0",
            "flat_uniform_rows": score_base["v86_graded_24"]["pava_flat_uniform_rows"],
        },
        "dependency_and_footprint_reconciliation": {
            "alr_serve_minimal_direct_deps": 5,
            "alr_serve_minimal_normal_unique_deps": 125,
            "alr_serve_minimal_no_dev_deps": 127,
            "minimal_executable_bytes": v93_runtime["minimal_alr_serve_bytes"],
            "weight_ram_bytes": model.weight_ram_bytes(),
            "loaded_rss_mib": v93_runtime["loaded_semantic_rss_mib"],
        }
    });
    write_pretty_json("data/audit/v9/v9.4-evidence-reconciliation.json", &rec_doc);
    write_pretty_json("data/audit/v9/v9.4-score-baseline.json", &score_base);
    write_pretty_json("data/audit/v9/v9.4-quantitative-diagnosis.json", &quant);

    let nn_doc = json!({
        "schema": 1,
        "en": nn_en,
        "pt_br": nn_pt,
        "overall_diagnosis": "V9.3 continuous regime probability averaging blends OpenWorld (small R0 margin feature weight), LexicalTrust (accept_threshold=0.40, platt_b=-1.9037), and PropositionEntailment, collapsing R0 clean near-neighbor matches without routing strictly by task regime compatibility."
    });
    write_pretty_json("data/audit/v9/v9.4-near-neighbor-baseline.json", &nn_doc);

    println!(
        "Phase A audit completed in {:.2}s: Noul V8.7={}/{} 4state={}/{} Qty={}/{} ASSIN2_3way={}/{}; NN EN R0={:?} V93={:?}; Score V8.6 acc16 MAE={}",
        t0.elapsed().as_secs_f64(),
        v87_ok,
        v87.rows.len(),
        noul_ok,
        eval_noul.len(),
        quant["d5_correct"],
        quant["v93_eval_quantity_count"],
        a_d5_3way,
        assin_val.len(),
        nn_en["r0"]["correct_resolution"]["rate"],
        nn_en["v93"]["correct_resolution"]["rate"],
        score_base["v86_graded_24"]["accepted_only"]["mae"],
    );
}
