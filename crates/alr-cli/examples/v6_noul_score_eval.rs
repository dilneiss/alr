//! V6 P2 (§15 & §16): Constrained Deterministic Noul Reasoning & Ordinal Monotonic Score Evaluation.
//!
//! Evaluates strictly on `dev` / `calibration` / `validation` splits (never `sealed_final` or `final_test`).
//! Writes:
//! * `data/audit/v6/v6-noul-deterministic.json`
//! * `data/audit/v6/v6-score-ordinal.json`

use alr_cli::kit_eval::evaluate_partition;
use alr_cli::kit_jev::load_catalog;
use alr_cli::kit_split_v2::Partition;
use alr_models::cognitive::spearman;
use alr_models::external_datasets::DatasetStore;
use alr_models::jev_playground::{
    JevAnswerOutput, JevDecisionRequest, JevQuestionInput, JevState, JevTypedJudgeEngine,
};
use alr_models::noul_predicates::{
    evaluate_predicate, score_ordinal_predictions, OrdinalScorePredictor, PredicateDecision,
    PredicateExpr,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

struct NoulCase {
    category: &'static str,
    state: &'static str,
    expr: PredicateExpr,
    expected: Option<bool>, // None means mandatory abstention
}

fn build_deterministic_noul_suite() -> Vec<NoulCase> {
    vec![
        // Quantitative comparisons + currency/percentage/unit conversion
        NoulCase {
            category: "numeric_currency_br",
            state: r#"{"order":{"total":"R$ 1.250,50"}}"#,
            expr: PredicateExpr::GreaterThan {
                field: "total".into(),
                value: 1000.0,
                unit: Some("currency".into()),
            },
            expected: Some(true),
        },
        NoulCase {
            category: "numeric_currency_us",
            state: r#"{"amount":"$849.99"}"#,
            expr: PredicateExpr::LessThan {
                field: "amount".into(),
                value: 1000.0,
                unit: Some("currency".into()),
            },
            expected: Some(true),
        },
        NoulCase {
            category: "numeric_cents_to_dollars",
            state: r#"{"fee":"2500 cents"}"#,
            expr: PredicateExpr::GreaterThan {
                field: "fee".into(),
                value: 30.0,
                unit: Some("currency".into()),
            },
            expected: Some(false),
        },
        NoulCase {
            category: "numeric_percentage_between",
            state: r#"{"discount":"12.5%"}"#,
            expr: PredicateExpr::Between {
                field: "discount".into(),
                min: 10.0,
                max: 20.0,
                unit: Some("%".into()),
            },
            expected: Some(true),
        },
        NoulCase {
            category: "numeric_between_false",
            state: "utilization: 94.2%",
            expr: PredicateExpr::Between {
                field: "utilization".into(),
                min: 20.0,
                max: 80.0,
                unit: Some("%".into()),
            },
            expected: Some(false),
        },
        NoulCase {
            category: "equal_string_case_insensitive",
            state: r#"{"approval_status":"Approved"}"#,
            expr: PredicateExpr::Equal {
                field: "approval_status".into(),
                value: Value::String("approved".into()),
                unit: None,
            },
            expected: Some(true),
        },
        NoulCase {
            category: "contains_substring",
            state: "notes: Urgent Wire Hold Requested by Compliance",
            expr: PredicateExpr::Contains {
                field: "notes".into(),
                needle: "compliance".into(),
                case_sensitive: false,
            },
            expected: Some(true),
        },
        // Dates & Durations
        NoulCase {
            category: "date_before_iso",
            state: r#"{"contract_end":"2026-11-15"}"#,
            expr: PredicateExpr::DateBefore {
                field: "contract_end".into(),
                date: "2026-12-01".into(),
            },
            expected: Some(true),
        },
        NoulCase {
            category: "date_after_br",
            state: r#"{"submitted_at":"20/11/2026"}"#,
            expr: PredicateExpr::DateAfter {
                field: "submitted_at".into(),
                date: "2026-12-01".into(),
            },
            expected: Some(false),
        },
        NoulCase {
            category: "duration_exceeds_hours",
            state: r#"{"wait":"36 hours"}"#,
            expr: PredicateExpr::DurationExceeds {
                field: "wait".into(),
                seconds: 24.0 * 3600.0,
            },
            expected: Some(true),
        },
        NoulCase {
            category: "duration_exceeds_pt_days_false",
            state: "prazo: 2 dias",
            expr: PredicateExpr::DurationExceeds {
                field: "prazo".into(),
                seconds: 5.0 * 86400.0,
            },
            expected: Some(false),
        },
        // Logical combinators: all_of, any_of, not
        NoulCase {
            category: "logical_all_of_not",
            state: r#"{"amount":1500,"two_fa":true,"frozen":false}"#,
            expr: PredicateExpr::AllOf {
                clauses: vec![
                    PredicateExpr::GreaterThan {
                        field: "amount".into(),
                        value: 1000.0,
                        unit: None,
                    },
                    PredicateExpr::Equal {
                        field: "two_fa".into(),
                        value: Value::Bool(true),
                        unit: None,
                    },
                    PredicateExpr::Not {
                        clause: Box::new(PredicateExpr::Equal {
                            field: "frozen".into(),
                            value: Value::Bool(true),
                            unit: None,
                        }),
                    },
                ],
            },
            expected: Some(true),
        },
        NoulCase {
            category: "logical_any_of_short_circuit_with_missing",
            state: r#"{"vip_tier":"platinum"}"#,
            expr: PredicateExpr::AnyOf {
                clauses: vec![
                    PredicateExpr::Equal {
                        field: "vip_tier".into(),
                        value: Value::String("platinum".into()),
                        unit: None,
                    },
                    PredicateExpr::GreaterThan {
                        field: "missing_balance".into(),
                        value: 100_000.0,
                        unit: None,
                    },
                ],
            },
            expected: Some(true),
        },
        NoulCase {
            category: "logical_all_of_false_short_circuit",
            state: r#"{"amount":25}"#,
            expr: PredicateExpr::AllOf {
                clauses: vec![
                    PredicateExpr::GreaterThan {
                        field: "amount".into(),
                        value: 500.0,
                        unit: None,
                    },
                    PredicateExpr::Contains {
                        field: "missing_notes".into(),
                        needle: "override".into(),
                        case_sensitive: false,
                    },
                ],
            },
            expected: Some(false),
        },
        // Mandatory Ungrounded Abstentions
        NoulCase {
            category: "abstain_missing_field",
            state: r#"{"customer":"Alice"}"#,
            expr: PredicateExpr::GreaterThan {
                field: "amount".into(),
                value: 100.0,
                unit: None,
            },
            expected: None,
        },
        NoulCase {
            category: "abstain_unparseable_number",
            state: r#"{"amount":"pending verification"}"#,
            expr: PredicateExpr::GreaterThan {
                field: "amount".into(),
                value: 100.0,
                unit: None,
            },
            expected: None,
        },
        NoulCase {
            category: "abstain_incompatible_unit",
            state: r#"{"sla":"12 hours"}"#,
            expr: PredicateExpr::GreaterThan {
                field: "sla".into(),
                value: 50.0,
                unit: Some("%".into()),
            },
            expected: None,
        },
        NoulCase {
            category: "abstain_unparseable_date",
            state: r#"{"expires":"next Tuesday"}"#,
            expr: PredicateExpr::DateBefore {
                field: "expires".into(),
                date: "2026-12-01".into(),
            },
            expected: None,
        },
    ]
}

fn eval_rubric_score_on_texts(
    engine: &JevTypedJudgeEngine,
    texts: &[&str],
    rubric: &[String],
    gold: &[f64],
) -> Value {
    let q = JevQuestionInput {
        r#type: "score".to_string(),
        instructions: Some("Rate along the ordered criteria scale".to_string()),
        criteria: Some(serde_json::to_value(rubric).unwrap()),
        proposition: None,
        threshold: None,
    };
    let mut preds = Vec::with_capacity(texts.len());
    for &t in texts {
        let mut qs = HashMap::new();
        qs.insert("score".to_string(), q.clone());
        let req = JevDecisionRequest {
            model: "alr-systemone-native-v1".into(),
            state: JevState::Texto(t.to_string()),
            questions: qs,
        };
        if let Ok(resp) = engine.evaluate(&req) {
            if let Some(JevAnswerOutput::Score { score, .. }) = resp.answers.get("score") {
                preds.push((*score as f64, score.round() as usize));
            }
        }
    }
    let m = score_ordinal_predictions(&preds, gold);
    serde_json::to_value(m).unwrap()
}

type DomainOrdinalCorpus = (
    &'static str,
    Vec<String>,
    Vec<(&'static str, usize)>,
    Vec<(&'static str, usize)>,
);

fn build_synthetic_domain_ordinal_corpora() -> Vec<DomainOrdinalCorpus> {
    vec![
        (
            "incident_severity_5_level",
            vec![
                "Cosmetic typo zero customer or service impact".into(),
                "Minor non-blocking UI quirk with easy workaround".into(),
                "Moderate regional slowdown degraded response times".into(),
                "Major service impairment blocking key customer workflows".into(),
                "Critical complete production outage security or financial loss".into(),
            ],
            vec![
                ("small tooltip typo in settings footer", 0),
                ("label alignment slightly off by 2 pixels", 0),
                ("optional dark mode toggle flickers briefly no data loss", 1),
                (
                    "export csv button needs second click harmless workaround",
                    1,
                ),
                ("api latency elevated to 900ms moderate slowdown", 2),
                ("notifications delayed by 15 minutes degraded throughput", 2),
                (
                    "checkout fails for 40 percent users major workflow blocked",
                    3,
                ),
                (
                    "payment webhooks failing major billing delay impacting orders",
                    3,
                ),
                (
                    "complete production outage database down total revenue loss",
                    4,
                ),
                (
                    "critical security breach unauthorized admin access emergency",
                    4,
                ),
            ],
            vec![
                ("minor wording typo inside documentation banner", 0),
                ("harmless UI spacing quirk with simple workaround", 1),
                (
                    "moderate database slowdown across eu-west degraded queue",
                    2,
                ),
                ("major checkout payment failure blocking customer orders", 3),
                ("critical complete outage data corruption emergency halt", 4),
            ],
        ),
        (
            "financial_risk_5_level",
            vec![
                "Read-only benign inquiry balanced verified".into(),
                "Low reversible account preference update".into(),
                "Moderate elevated transfer requiring audit log".into(),
                "High irreversible external payout suspicious mismatch".into(),
                "Extreme fraud breach unauthorized account drain".into(),
            ],
            vec![
                ("read only balance inquiry authenticated session", 0),
                ("list public product catalog zero mutations", 0),
                ("update notification language preference reversible", 1),
                ("request digital receipt copy low impact reversible", 1),
                ("wire transfer above daily average requiring audit log", 2),
                ("moderate address change prior to international dispatch", 2),
                (
                    "high irreversible external wire new beneficiary mismatch",
                    3,
                ),
                (
                    "large irreversible payout without secondary confirmation",
                    3,
                ),
                (
                    "extreme unauthorized account drain confirmed fraud breach",
                    4,
                ),
                (
                    "mass wipe production ledger irreversible security breach",
                    4,
                ),
            ],
            vec![
                ("read only public FAQ query verified", 0),
                ("reversible theme preference change", 1),
                ("moderate transfer requiring verification audit log", 2),
                ("irreversible large wire new external destination", 3),
                ("confirmed fraud unauthorized drain critical breach", 4),
            ],
        ),
        (
            "ticket_priority_4_level",
            vec![
                "Low backlog nice-to-have feature suggestion".into(),
                "Normal standard question 24h SLA".into(),
                "High blocking billing or access issue urgent".into(),
                "Urgent regulatory legal deadline immediate outage".into(),
            ],
            vec![
                ("feature request nicer chart colors backlog", 0),
                ("suggestion for future mobile widget nice to have", 0),
                ("standard billing invoice question 24h SLA", 1),
                ("normal how do i reset two factor code", 1),
                ("high urgent account locked blocking work", 2),
                ("blocking charge failure high priority support", 2),
                ("immediate regulatory compliance breach deadline today", 3),
                (
                    "urgent production system down affecting all enterprise users",
                    3,
                ),
            ],
            vec![
                ("low priority backlog enhancement suggestion", 0),
                ("standard general support inquiry normal SLA", 1),
                ("urgent blocking card locked high priority", 2),
                ("immediate outage legal escalation deadline", 3),
            ],
        ),
    ]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== V6 P2 (§15 & §16): Constrained Deterministic Noul & Ordinal Score ===");
    let engine = JevTypedJudgeEngine::new();

    // -------------------------------------------------------------------------
    // §15 Part 1: Deterministic Constrained Predicate Reasoning & Abstention
    // -------------------------------------------------------------------------
    let det_cases = build_deterministic_noul_suite();
    let mut det_correct = 0usize;
    let mut det_abstain_ok = 0usize;
    let mut det_false_accept = 0usize;
    let mut det_rows = Vec::new();
    for c in &det_cases {
        // Test through JevTypedJudgeEngine end-to-end REST question envelope!
        let mut qs = HashMap::new();
        qs.insert(
            "check".to_string(),
            JevQuestionInput {
                r#type: "noul".into(),
                instructions: Some("Deterministic predicate verification".into()),
                criteria: Some(json!({ "predicate": c.expr })),
                proposition: None,
                threshold: None,
            },
        );
        let req = JevDecisionRequest {
            model: "alr-systemone-native-v1".into(),
            state: JevState::Texto(c.state.to_string()),
            questions: qs,
        };
        let resp = engine.evaluate(&req)?;
        let ans_p = match resp.answers.get("check") {
            Some(JevAnswerOutput::Noul { noul }) => *noul,
            _ => 0.5,
        };
        let direct = evaluate_predicate(&c.expr, c.state);
        let matched = match (c.expected, direct.decision.clone()) {
            (Some(want), PredicateDecision::True) => want,
            (Some(want), PredicateDecision::False) => !want,
            (None, PredicateDecision::Abstain) => {
                det_abstain_ok += 1;
                true
            }
            (None, _) => {
                det_false_accept += 1;
                false
            }
            (Some(_), PredicateDecision::Abstain) => false,
        };
        if matched {
            det_correct += 1;
        }
        det_rows.push(json!({
            "category": c.category,
            "expected": c.expected,
            "predicted_decision": direct.decision,
            "engine_p_true": ans_p,
            "abstain_reason": direct.abstain_reason,
            "correct": matched,
        }));
    }

    // Also test Kit-JEV v2 Dev + Validation (strictly skipping SealedFinal!)
    let catalog = load_catalog().map_err(std::io::Error::other)?;
    let (kit_dev, _) =
        evaluate_partition(&catalog, &engine, "dev", |id| Partition::Dev.includes(id));
    let (kit_val, _) = evaluate_partition(&catalog, &engine, "validation", |id| {
        Partition::Validation.includes(id)
    });

    let extract_prim = |eval: &alr_cli::kit_eval::SplitEvaluation, prim: &str| -> Value {
        eval.by_primitive
            .iter()
            .find(|p| p.primitive == prim)
            .map(|p| serde_json::to_value(p).unwrap())
            .unwrap_or(Value::Null)
    };

    let noul_report = json!({
        "experiment": "v6_p2_deterministic_noul",
        "deterministic_predicate_suite": {
            "total": det_cases.len(),
            "correct": det_correct,
            "accuracy": det_correct as f64 / det_cases.len().max(1) as f64,
            "ungrounded_abstain_exact": det_abstain_ok,
            "ungrounded_false_accepts": det_false_accept,
            "cases": det_rows,
        },
        "kit_jev_v2_noul": {
            "dev": extract_prim(&kit_dev, "noul"),
            "validation": extract_prim(&kit_val, "noul"),
            "sealed_final_executed": false,
        }
    });
    let out_noul = Path::new("data/audit/v6/v6-noul-deterministic.json");
    if let Some(p) = out_noul.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(out_noul, serde_json::to_vec_pretty(&noul_report)?)?;
    println!(
        "  [Noul §15] DetPred={}/{} ({:.1}%), UngroundedFA={}, KitJEV Val Noul raw_agr={}",
        det_correct,
        det_cases.len(),
        det_correct as f64 / det_cases.len().max(1) as f64 * 100.0,
        det_false_accept,
        extract_prim(&kit_val, "noul")["summary"]["raw_agreement"]
    );
    println!("wrote {}", out_noul.display());

    // -------------------------------------------------------------------------
    // §16 Part 2: Ordinal & Monotonic Regression for Score
    // -------------------------------------------------------------------------
    // Task A: Real ASSIN 2 Validation STS Similarity binned cleanly into [0..=4] levels!
    let ds = DatasetStore::from_env();
    let assin2 = ds.load_dev_assin2_bundle()?;
    let assin_tr_texts: Vec<String> = assin2
        .train
        .iter()
        .map(|p| {
            format!("{} [SEP] {} [overlap={}]", p.premise, p.hypothesis, {
                let p_toks: std::collections::BTreeSet<_> = p
                    .premise
                    .to_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| w.len() >= 3)
                    .map(str::to_string)
                    .collect();
                let h_toks: std::collections::BTreeSet<_> = p
                    .hypothesis
                    .to_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| w.len() >= 3)
                    .map(str::to_string)
                    .collect();
                p_toks.intersection(&h_toks).count()
            })
        })
        .collect();
    let assin_tr_refs: Vec<&str> = assin_tr_texts.iter().map(String::as_str).collect();
    let assin_tr_levels: Vec<usize> = assin2
        .train
        .iter()
        .map(|p| (p.similarity - 1.0).round().clamp(0.0, 4.0) as usize)
        .collect();
    let assin_val_texts: Vec<String> = assin2
        .validation
        .iter()
        .map(|p| {
            format!("{} [SEP] {} [overlap={}]", p.premise, p.hypothesis, {
                let p_toks: std::collections::BTreeSet<_> = p
                    .premise
                    .to_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| w.len() >= 3)
                    .map(str::to_string)
                    .collect();
                let h_toks: std::collections::BTreeSet<_> = p
                    .hypothesis
                    .to_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| w.len() >= 3)
                    .map(str::to_string)
                    .collect();
                p_toks.intersection(&h_toks).count()
            })
        })
        .collect();
    let assin_val_refs: Vec<&str> = assin_val_texts.iter().map(String::as_str).collect();
    let assin_val_gold: Vec<f64> = assin2
        .validation
        .iter()
        .map(|p| (p.similarity - 1.0).clamp(0.0, 4.0))
        .collect();

    let assin_ordinal = OrdinalScorePredictor::fit(&assin_tr_refs, &assin_tr_levels, 5, 42)?;
    let assin_preds: Vec<(f64, usize)> = assin_val_refs
        .iter()
        .map(|t| {
            let p = assin_ordinal.predict(t);
            (p.expected_score, p.predicted_level)
        })
        .collect();
    let assin_metrics = score_ordinal_predictions(&assin_preds, &assin_val_gold);

    let assin_rubric = vec![
        "Completely unrelated sentences zero overlap".to_string(),
        "Marginally related different topic".to_string(),
        "Somewhat similar sharing partial context".to_string(),
        "Mostly equivalent same event minor differences".to_string(),
        "Paraphrase identical meaning complete entailment".to_string(),
    ];
    let assin_rubric_metrics =
        eval_rubric_score_on_texts(&engine, &assin_val_refs, &assin_rubric, &assin_val_gold);

    // Task B: Domain Severity / Risk / Priority Ordinal Corpora + Directional Monotonicity Checks
    let mut domain_results = Vec::new();
    let mut total_mono_ok = 0usize;
    let mut total_mono_cnt = 0usize;
    for (task_name, rubric, tr, te) in build_synthetic_domain_ordinal_corpora() {
        let tr_texts: Vec<&str> = tr.iter().map(|x| x.0).collect();
        let tr_lvls: Vec<usize> = tr.iter().map(|x| x.1).collect();
        let te_texts: Vec<&str> = te.iter().map(|x| x.0).collect();
        let te_gold: Vec<f64> = te.iter().map(|x| x.1 as f64).collect();
        let num_l = rubric.len();

        let ord_model = OrdinalScorePredictor::fit(&tr_texts, &tr_lvls, num_l, 17)?;
        let ord_preds: Vec<(f64, usize)> = te_texts
            .iter()
            .map(|t| {
                let p = ord_model.predict(t);
                (p.expected_score, p.predicted_level)
            })
            .collect();
        let ord_metrics = score_ordinal_predictions(&ord_preds, &te_gold);
        let rubric_metrics = eval_rubric_score_on_texts(&engine, &te_texts, &rubric, &te_gold);

        // Monotonicity check: expected score on held-out ordered ladder must satisfy s[i+1] >= s[i] - 1e-3!
        let mut mono_pairs_ok = 0usize;
        let mono_pairs_tot = ord_preds.len().saturating_sub(1);
        for w in ord_preds.windows(2) {
            if w[1].0 + 1e-3 >= w[0].0 {
                mono_pairs_ok += 1;
            }
        }
        total_mono_ok += mono_pairs_ok;
        total_mono_cnt += mono_pairs_tot;
        let rho =
            spearman(&ord_preds.iter().map(|x| x.0).collect::<Vec<_>>(), &te_gold).unwrap_or(0.0);
        domain_results.push(json!({
            "task": task_name,
            "levels": num_l,
            "rubric_baseline": rubric_metrics,
            "ordinal_cumulative_link": ord_metrics,
            "monotonic_pairs_ok": mono_pairs_ok,
            "monotonic_pairs_total": mono_pairs_tot,
            "spearman_rho": rho,
        }));
    }

    let score_report = json!({
        "experiment": "v6_p2_ordinal_monotonic_score",
        "assin2_real_sts_ordinal_5level": {
            "train_examples": assin_tr_refs.len(),
            "val_examples": assin_val_refs.len(),
            "rubric_baseline": assin_rubric_metrics,
            "ordinal_cumulative_link": assin_metrics,
        },
        "domain_ordinal_tasks": domain_results,
        "monotonicity_summary": {
            "pairs_ok": total_mono_ok,
            "pairs_total": total_mono_cnt,
            "pass_rate": total_mono_ok as f64 / total_mono_cnt.max(1) as f64,
        },
        "kit_jev_v2_score": {
            "dev": extract_prim(&kit_dev, "score"),
            "validation": extract_prim(&kit_val, "score"),
            "sealed_final_executed": false,
        }
    });
    let out_score = Path::new("data/audit/v6/v6-score-ordinal.json");
    std::fs::write(out_score, serde_json::to_vec_pretty(&score_report)?)?;
    println!(
        "  [Score §16 ASSIN2 Val] Ordinal MAE={:.3} RMSE={:.3} Rho={:.3} Exact={:.1}% Tol1={:.1}% | Rubric MAE={:.3} Rho={:.3}",
        assin_metrics.mae,
        assin_metrics.rmse,
        assin_metrics.spearman_rho,
        assin_metrics.exact_agreement * 100.0,
        assin_metrics.within_one_agreement * 100.0,
        assin_rubric_metrics["mae"].as_f64().unwrap_or(0.0),
        assin_rubric_metrics["spearman_rho"].as_f64().unwrap_or(0.0),
    );
    println!(
        "  [Score §16 Monotonicity] {}/{} ({:.1}%)",
        total_mono_ok,
        total_mono_cnt,
        total_mono_ok as f64 / total_mono_cnt.max(1) as f64 * 100.0
    );
    println!("wrote {}", out_score.display());
    Ok(())
}
