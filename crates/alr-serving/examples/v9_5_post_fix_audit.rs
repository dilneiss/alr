//! ALR V9.5 Phase A Post-Fix Audit:
//! Records `post_fix_v95` inside `data/audit/v9/v9.5-score-acceptance-audit.json` while
//! preserving `pre_fix_v94` intact, verifying elimination of `"Premise: "` and
//! `is_cross_lingual_pair` acceptance bypasses plus explicit `sts_pair` task semantics.

#[path = "common/mod.rs"]
#[allow(dead_code)]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::dynamic_score::{ordinal_metrics_separated, parse_rubric};
use alr_models::external_datasets::sha256_hex;
use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v94::{evaluate_score_v94, evaluate_score_v94_sts_pair};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use v9_data::{read_json, read_jsonl, AssinRow};

#[derive(Deserialize)]
struct LockedCandidateEntry {
    path: String,
    sha256: String,
}

#[derive(Deserialize)]
struct V94SelectionLock {
    primary_candidate: String,
    locked: BTreeMap<String, LockedCandidateEntry>,
}

#[derive(Deserialize)]
struct ScoreSuiteRow {
    split: String,
    gen_level: String,
    text: String,
    rubric: Value,
    gold_score: Option<f64>,
    abstain_expected: bool,
}

fn eval_score_suite_post(model: &SemanticCompilerModel, rows: &[ScoreSuiteRow]) -> Value {
    let mut norm_pairs = Vec::new();
    let mut norm_gold = Vec::new();
    let mut acc_count = 0usize;
    let mut exact_acc = 0usize;
    let mut within1_acc = 0usize;
    let mut ood_total = 0usize;
    let mut ood_abstained = 0usize;
    let mut interval_hits = 0usize;
    let mut interval_accepted = 0usize;
    let mut iw_sum = 0.0f64;
    let mut ece_bins = [(0usize, 0.0f64, 0.0f64); 10];
    let mut g8_tot = 0usize;
    let mut g8_acc = 0usize;
    let mut g8_ex = 0usize;

    for r in rows.iter().filter(|r| r.split == "eval") {
        let rb = parse_rubric(&r.rubric).expect("rubric");
        let out = evaluate_score_v94(model, &r.text, &rb);
        if r.abstain_expected {
            ood_total += 1;
            if out.abstained {
                ood_abstained += 1;
            }
            continue;
        }
        let gold_s = r.gold_score.unwrap_or(0.0);
        let gold_n = ((gold_s - rb.min) / rb.range()).clamp(0.0, 1.0);
        let pred_n = ((out.score - rb.min) / rb.range()).clamp(0.0, 1.0);
        let step_s = rb.range() / (rb.levels.len().max(2) - 1) as f64;
        let is_exact = (out.score - gold_s).abs() < 0.5 * step_s;
        let is_w1 = (out.score - gold_s).abs() <= step_s + 1e-9;

        norm_pairs.push((pred_n, out.abstained));
        norm_gold.push(gold_n);

        if r.gen_level == "G8_cross_lingual" {
            g8_tot += 1;
            if !out.abstained {
                g8_acc += 1;
                if is_exact {
                    g8_ex += 1;
                }
            }
        }
        if !out.abstained {
            acc_count += 1;
            if is_exact {
                exact_acc += 1;
            }
            if is_w1 {
                within1_acc += 1;
            }
            interval_accepted += 1;
            iw_sum += ((out.interval_80.1 - out.interval_80.0) / rb.range()).clamp(0.0, 1.0);
            if gold_s >= out.interval_80.0 - 1e-6 && gold_s <= out.interval_80.1 + 1e-6 {
                interval_hits += 1;
            }
            let pc = out.confidence.clamp(1e-6, 1.0 - 1e-6);
            let y = if is_exact { 1.0 } else { 0.0 };
            let bi = ((pc * 10.0).floor() as usize).min(9);
            ece_bins[bi].0 += 1;
            ece_bins[bi].1 += pc;
            ece_bins[bi].2 += y;
        }
    }
    let sep = ordinal_metrics_separated(&norm_pairs, &norm_gold, 0.25);
    let mut ece = 0.0f64;
    if interval_accepted > 0 {
        for (c, sp, sy) in &ece_bins {
            if *c > 0 {
                ece += (*c as f64 / interval_accepted as f64)
                    * ((*sp / *c as f64) - (*sy / *c as f64)).abs();
            }
        }
    }
    json!({
        "scored_rows": norm_gold.len(),
        "accepted_rows": acc_count,
        "coverage": acc_count as f64 / norm_gold.len().max(1) as f64,
        "accepted_exact": exact_acc as f64 / acc_count.max(1) as f64,
        "accepted_within_one": within1_acc as f64 / acc_count.max(1) as f64,
        "accepted_norm_mae": sep.accepted_only.mae,
        "accepted_spearman": sep.accepted_only.spearman,
        "ece_exact": ece,
        "ood_total": ood_total,
        "ood_abstain_rate": ood_abstained as f64 / ood_total.max(1) as f64,
        "interval_80_coverage": interval_hits as f64 / interval_accepted.max(1) as f64,
        "mean_interval_width_norm": iw_sum / interval_accepted.max(1) as f64,
        "g8_cross_lingual": {
            "total": g8_tot,
            "accepted": g8_acc,
            "coverage": g8_acc as f64 / g8_tot.max(1) as f64,
            "exact": g8_ex as f64 / g8_acc.max(1) as f64,
        }
    })
}

fn eval_assin_sts_mode(model: &SemanticCompilerModel, assin_val: &[AssinRow], mode: &str) -> Value {
    let sts_rubric = parse_rubric(&json!({
        "direction": "ascending",
        "min": 1.0,
        "max": 5.0,
        "levels": [
            "completely unrelated events with different entities and opposite meanings",
            "mostly unrelated topics sharing only minor background context",
            "roughly related topic differing in major details or participants",
            "mostly equivalent meaning with minor omitted or differing details",
            "completely equivalent paraphrase describing the exact same factual event"
        ]
    }))
    .expect("sts rubric");
    let mut pairs = Vec::new();
    let mut gold = Vec::new();
    let mut acc = 0usize;
    let mut ex = 0usize;
    let mut iv_hit = 0usize;
    for r in assin_val {
        let out = match mode {
            "raw_with_premise_string" => {
                let q = format!("Premise: {} || Hypothesis: {}", r.premise, r.hypothesis);
                evaluate_score_v94(model, &q, &sts_rubric)
            }
            "explicit_sts_pair_profile" => {
                evaluate_score_v94_sts_pair(model, &r.premise, &r.hypothesis, &sts_rubric)
            }
            _ => {
                let q = format!("{} | {}", r.premise, r.hypothesis);
                evaluate_score_v94(model, &q, &sts_rubric)
            }
        };
        pairs.push((out.score, out.abstained));
        gold.push(r.similarity);
        if !out.abstained {
            acc += 1;
            if (out.score - r.similarity).abs() < 0.5 {
                ex += 1;
            }
            if r.similarity >= out.interval_80.0 - 1e-6 && r.similarity <= out.interval_80.1 + 1e-6
            {
                iv_hit += 1;
            }
        }
    }
    let sep = ordinal_metrics_separated(&pairs, &gold, 1.0);
    json!({
        "mode": mode,
        "total": assin_val.len(),
        "accepted": acc,
        "coverage": acc as f64 / assin_val.len().max(1) as f64,
        "accepted_exact": ex as f64 / acc.max(1) as f64,
        "accepted_spearman": sep.accepted_only.spearman,
        "interval_80_coverage": iv_hit as f64 / acc.max(1) as f64,
    })
}

fn main() {
    let lock: V94SelectionLock = read_json("data/datasets/dev_export/v9_4_cache/selection.json");
    let primary_entry = &lock.locked[&lock.primary_candidate];
    let raw = std::fs::read(&primary_entry.path).unwrap();
    assert_eq!(sha256_hex(&raw), primary_entry.sha256);
    let m94 = SemanticCompilerModel::from_bytes(&raw).unwrap();

    let score_rows: Vec<ScoreSuiteRow> = read_jsonl("data/eval/v9/v9_4_score_suite.jsonl");
    let assin_val: Vec<AssinRow> = read_jsonl("data/datasets/dev_export/assin2/validation.jsonl");

    let post_suite = eval_score_suite_post(&m94, &score_rows);
    let post_sts_raw_premise = eval_assin_sts_mode(&m94, &assin_val, "raw_with_premise_string");
    let post_sts_no_prefix = eval_assin_sts_mode(&m94, &assin_val, "raw_no_prefix");
    let post_sts_explicit_profile =
        eval_assin_sts_mode(&m94, &assin_val, "explicit_sts_pair_profile");

    let sev_rubric = parse_rubric(&json!({
        "rubric_id": "incident_sev_0_4",
        "direction": "ascending",
        "min": 0.0,
        "max": 4.0,
        "levels": [
            "compliant: normal operation without customer impact",
            "watch: minor cosmetic glitch resolved cleanly",
            "deviation: intermittent checkout lag requiring retry",
            "outage: major outage blocking orders",
            "critical: data breach and unauthorized fund loss"
        ]
    }))
    .unwrap();
    let probe_specs = [
        ("gibberish_plain", "bananas orbit galaxies on Tuesday."),
        (
            "gibberish_premise_prefix",
            "Premise: bananas orbit galaxies on Tuesday || Hypothesis: unrelated astronomy",
        ),
        (
            "unrelated_weather_plain",
            "The sunny coastal breeze brought mild temperatures across northern beaches.",
        ),
        (
            "unrelated_weather_premise_prefix",
            "Premise: The sunny coastal breeze brought mild temperatures || Hypothesis: Beaches were warm today.",
        ),
        (
            "fake_pt_stopword_en_rubric",
            "nao para com bananas galaxies Tuesday orbit",
        ),
        (
            "valid_unrelated_pt_on_en_rubric",
            "A receita de bolo de chocolate leva tres ovos e farinha de trigo com leite.",
        ),
        (
            "genuine_en_outage_plain",
            "Major outage blocking orders across checkout.",
        ),
        (
            "genuine_en_outage_premise_prefix",
            "Premise: Major outage blocking orders across checkout || Hypothesis: severe outage blocking customer orders",
        ),
        (
            "equiv_assin_no_prefix",
            "Uma crianca esta brincando na grama verde. | Um menino brinca no gramado.",
        ),
        (
            "equiv_assin_with_prefix",
            "Premise: Uma crianca esta brincando na grama verde. || Hypothesis: Um menino brinca no gramado.",
        ),
    ];
    let mut adv_results = Vec::new();
    for (name, q) in probe_specs {
        let out = evaluate_score_v94(&m94, q, &sev_rubric);
        adv_results.push(json!({
            "probe": name,
            "query": q,
            "abstained": out.abstained,
            "score": out.score,
            "evidence_strength": out.evidence_strength,
            "confidence": out.confidence,
            "reason": out.reason,
        }));
    }

    let audit_path = "data/audit/v9/v9.5-score-acceptance-audit.json";
    let mut existing: Value = read_json(audit_path);
    if let Some(obj) = existing.as_object_mut() {
        obj.insert(
            "post_fix_v95".to_string(),
            json!({
                "score_suite_eval": post_suite,
                "assin2_sts_raw_premise_prefix_string": post_sts_raw_premise,
                "assin2_sts_raw_no_prefix": post_sts_no_prefix,
                "assin2_sts_explicit_sts_pair_profile": post_sts_explicit_profile,
                "adversarial_probes_on_incident_rubric": adv_results,
            }),
        );
    }
    std::fs::write(
        audit_path,
        format!("{}\n", serde_json::to_string_pretty(&existing).unwrap()),
    )
    .unwrap();
    println!("Updated {audit_path} with post_fix_v95 cleanly.");
}
