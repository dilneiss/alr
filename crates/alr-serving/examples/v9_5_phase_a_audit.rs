//! ALR V9.5 Phase A Pre-Fix Audit:
//! 1. Reproduces exact frozen `v94_dim96_seed11` V9.4 baseline + 5-seed means separately -> `v9.5-baseline.json`.
//! 2. Reconciles historical V9.3 evidence vs V9.4 replay deltas -> `v9.5-evidence-reconciliation.json`.
//! 3. Measures exact pre-fix `Premise: ` and `cross_lingual` Score exception impacts -> `v9.5-score-acceptance-audit.json`.
//!
//! NEVER touches `final_test`, `sealed_final`, or `data/datasets/raw/*`.

#[path = "common/mod.rs"]
#[allow(dead_code)]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::dynamic_score::{ordinal_metrics_separated, parse_rubric};
use alr_models::external_datasets::sha256_hex;
use alr_models::jev_playground::NoulDecisionState;
use alr_models::noul_v93::evaluate_noul_v93;
use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v94::evaluate_score_v94;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use v9_data::{
    collect_dev_eval_views, rate_obj, read_json, read_jsonl, summarize_split_with_ranking,
    AssinRow, DescPair, IdCase, NamedCand, NaturalSplits, OosCase, SuiteMeta,
};

#[derive(Deserialize)]
struct LockedCandidateEntry {
    name: String,
    path: String,
    sha256: String,
    #[serde(default)]
    weight_ram_bytes: usize,
}

#[derive(Deserialize)]
struct V94SelectionLock {
    primary_candidate: String,
    locked: BTreeMap<String, LockedCandidateEntry>,
}

#[derive(Deserialize)]
struct V93SelectionLock {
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

#[derive(Deserialize)]
struct V93ReasoningRow {
    split: String,
    task: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    family: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    proposition: String,
    #[serde(default)]
    expected_state: String,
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

fn load_model(entry: &LockedCandidateEntry) -> SemanticCompilerModel {
    let raw = std::fs::read(&entry.path).unwrap_or_else(|e| panic!("read {}: {e}", entry.path));
    assert_eq!(
        sha256_hex(&raw),
        entry.sha256,
        "sha mismatch for {}",
        entry.name
    );
    SemanticCompilerModel::from_bytes(&raw).expect("decode alrsr1")
}

fn write_pretty(path: &str, v: &Value) {
    if let Some(p) = Path::new(path).parent() {
        std::fs::create_dir_all(p).expect("mkdir");
    }
    std::fs::write(
        path,
        format!("{}\n", serde_json::to_string_pretty(v).unwrap()),
    )
    .expect("write json");
}

fn eval_score_suite(model: &SemanticCompilerModel, rows: &[ScoreSuiteRow]) -> Value {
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
        "accepted_kendall": sep.accepted_only.kendall,
        "ece_exact": ece,
        "ood_total": ood_total,
        "ood_abstain_rate": ood_abstained as f64 / ood_total.max(1) as f64,
        "ood_far": (ood_total - ood_abstained) as f64 / ood_total.max(1) as f64,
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

fn eval_assin_sts(
    model: &SemanticCompilerModel,
    assin_val: &[AssinRow],
    use_premise_prefix: bool,
) -> Value {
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
    let mut w1 = 0usize;
    let mut iv_hit = 0usize;
    for r in assin_val {
        let q = if use_premise_prefix {
            format!("Premise: {} || Hypothesis: {}", r.premise, r.hypothesis)
        } else {
            format!("{} | {}", r.premise, r.hypothesis)
        };
        let out = evaluate_score_v94(model, &q, &sts_rubric);
        pairs.push((out.score, out.abstained));
        gold.push(r.similarity);
        if !out.abstained {
            acc += 1;
            if (out.score - r.similarity).abs() < 0.5 {
                ex += 1;
            }
            if (out.score - r.similarity).abs() <= 1.0 + 1e-9 {
                w1 += 1;
            }
            if r.similarity >= out.interval_80.0 - 1e-6 && r.similarity <= out.interval_80.1 + 1e-6
            {
                iv_hit += 1;
            }
        }
    }
    let sep = ordinal_metrics_separated(&pairs, &gold, 1.0);
    json!({
        "use_premise_prefix": use_premise_prefix,
        "total": assin_val.len(),
        "accepted": acc,
        "coverage": acc as f64 / assin_val.len().max(1) as f64,
        "accepted_exact": ex as f64 / acc.max(1) as f64,
        "accepted_within_one": w1 as f64 / acc.max(1) as f64,
        "accepted_mae": sep.accepted_only.mae,
        "accepted_spearman": sep.accepted_only.spearman,
        "interval_80_coverage": iv_hit as f64 / acc.max(1) as f64,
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

fn eval_noul_summary(model: &SemanticCompilerModel, assin_val: &[AssinRow]) -> Value {
    let v87: V87Json = read_json("data/audit/v8/v8.7-noul-reliability.json");
    let mut v87_ok = 0usize;
    for r in &v87.rows {
        let d = evaluate_noul_v93(&r.state, &r.proposition, Some(model), None);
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

    let rows: Vec<V93ReasoningRow> = read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
    let eval_78: Vec<&V93ReasoningRow> = rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "noul_4state")
        .collect();
    let states = ["TRUE", "FALSE", "CONFLICTING_EVIDENCE", "UNKNOWN"];
    let mut ok78 = 0usize;
    let mut qty_ok = 0usize;
    let mut qty_tot = 0usize;
    let mut tp = [0usize; 4];
    let mut fp = [0usize; 4];
    let mut fn_c = [0usize; 4];
    for r in &eval_78 {
        let d = evaluate_noul_v93(&r.state, &r.proposition, Some(model), None);
        let pred = match d.state {
            NoulDecisionState::True => "TRUE",
            NoulDecisionState::False => "FALSE",
            NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
            NoulDecisionState::Unknown => "UNKNOWN",
        };
        if pred == r.expected_state {
            ok78 += 1;
        }
        if r.phenomena.iter().any(|p| p == "quantity") {
            qty_tot += 1;
            if pred == r.expected_state {
                qty_ok += 1;
            }
        }
        for (i, s) in states.iter().enumerate() {
            match (r.expected_state == *s, pred == *s) {
                (true, true) => tp[i] += 1,
                (false, true) => fp[i] += 1,
                (true, false) => fn_c[i] += 1,
                (false, false) => {}
            }
        }
    }
    let macro_f1: f64 = (0..4)
        .map(|i| {
            let d = (2 * tp[i] + fp[i] + fn_c[i]) as f64;
            if d > 0.0 {
                (2 * tp[i]) as f64 / d
            } else {
                0.0
            }
        })
        .sum::<f64>()
        / 4.0;

    let mut assin_ok = 0usize;
    for r in assin_val {
        let gold_ent = r.entailment == "entailment";
        let d = evaluate_noul_v93(&r.premise, &r.hypothesis, Some(model), None);
        let p_ent = d.relation_probs[0] >= d.relation_probs[1]
            && d.relation_probs[0] >= d.relation_probs[2];
        if p_ent == gold_ent {
            assin_ok += 1;
        }
    }

    json!({
        "v87_controlled": rate_obj(v87_ok, v87.rows.len()),
        "eval_78_4state": rate_obj(ok78, eval_78.len()),
        "macro_f1": macro_f1,
        "conflicting_recall": rate_obj(tp[2], tp[2] + fn_c[2]),
        "conflicting_precision": rate_obj(tp[2], tp[2] + fp[2]),
        "quantity_regression": rate_obj(qty_ok, qty_tot),
        "assin2_binary_entailment": rate_obj(assin_ok, assin_val.len()),
    })
}

fn main() {
    let _ = common::capture("v9.5", "phase_a_audit", 0);

    let v94_lock: V94SelectionLock =
        read_json("data/datasets/dev_export/v9_4_cache/selection.json");
    let v93_lock: V93SelectionLock =
        read_json("data/datasets/dev_export/v9_3_cache/selection.json");
    let primary_entry = &v94_lock.locked[&v94_lock.primary_candidate];
    let m94 = load_model(primary_entry);
    let m93 = load_model(&v93_lock.locked["v93_dim96_seed11"]);

    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");
    let (dev_views, _, _) = collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);
    let (nn_en_id, nn_en_miss, nn_pt_id, nn_pt_miss) = load_v93_near_neighbor_eval();
    let score_suite: Vec<ScoreSuiteRow> = read_jsonl("data/eval/v9/v9_4_score_suite.jsonl");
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

    // 1. Exact V9.4 single-seed (`v94_dim96_seed11`) reproduction
    let score_metrics = eval_score_suite(&m94, &score_suite);
    let assin_sts_prefixed = eval_assin_sts(&m94, &assin_val, true);
    let assin_sts_unprefixed = eval_assin_sts(&m94, &assin_val, false);
    let noul_94 = eval_noul_summary(&m94, &assin_val);
    let noul_93 = eval_noul_summary(&m93, &assin_val);

    let choice_splits = [
        ("banking77", &dev_views["banking77"]),
        ("banking77_paraphrase", &dev_views["banking77_paraphrase"]),
        ("clinc150", &dev_views["clinc150"]),
        ("clinc150_natural_oos", &dev_views["clinc150_natural_oos"]),
        ("assin2", &dev_views["assin2"]),
        ("legacy_en", &dev_views["legacy_en"]),
        ("legacy_pt-BR", &dev_views["legacy_pt-BR"]),
        ("v91_bilingual_en", &dev_views["v91_bilingual_en"]),
        ("v91_bilingual_pt-BR", &dev_views["v91_bilingual_pt-BR"]),
        ("v92_untouched_en", &dev_views["v92_untouched_en"]),
        ("v92_untouched_pt-BR", &dev_views["v92_untouched_pt-BR"]),
    ];
    let mut ch94 = serde_json::Map::new();
    let mut ch93 = serde_json::Map::new();
    for (name, (ids, miss)) in choice_splits {
        ch94.insert(
            name.into(),
            summarize_split_with_ranking(name, Some(&m94), ids, miss),
        );
        ch93.insert(
            name.into(),
            summarize_split_with_ranking(name, Some(&m93), ids, miss),
        );
    }
    ch94.insert(
        "v93_near_neighbor_en".into(),
        summarize_split_with_ranking("v93_near_neighbor_en", Some(&m94), &nn_en_id, &nn_en_miss),
    );
    ch94.insert(
        "v93_near_neighbor_pt_br".into(),
        summarize_split_with_ranking(
            "v93_near_neighbor_pt_br",
            Some(&m94),
            &nn_pt_id,
            &nn_pt_miss,
        ),
    );
    ch93.insert(
        "v93_near_neighbor_en".into(),
        summarize_split_with_ranking("v93_near_neighbor_en", Some(&m93), &nn_en_id, &nn_en_miss),
    );
    ch93.insert(
        "v93_near_neighbor_pt_br".into(),
        summarize_split_with_ranking(
            "v93_near_neighbor_pt_br",
            Some(&m93),
            &nn_pt_id,
            &nn_pt_miss,
        ),
    );

    // Separate five-seed Score mean across seeds 11, 23, 37, 51, 71
    let mut five_seed_rows = Vec::new();
    for key in [
        "v94_dim96_seed11",
        "v94_dim96_seed23",
        "v94_dim96_seed37",
        "v94_dim96_seed51",
        "v94_dim96_seed71",
    ] {
        let m = load_model(&v94_lock.locked[key]);
        let ev = eval_score_suite(&m, &score_suite);
        five_seed_rows.push(json!({ "candidate": key, "suite_eval": ev }));
    }

    let prof94: Value = read_json("data/audit/v9/v9.4-runtime-profiles.json");
    let reg94: Value = read_json("data/audit/v9/v9.4-regression.json");
    let ver94: Value = read_json("data/audit/v9/v9.4-promotion-verdict.json");

    write_pretty(
        "data/audit/v9/v9.5-baseline.json",
        &json!({
            "schema": 1,
            "primary_candidate": v94_lock.primary_candidate,
            "single_seed_weight_ram_bytes": primary_entry.weight_ram_bytes,
            "score_suite_eval": score_metrics,
            "assin2_sts": assin_sts_prefixed,
            "noul": noul_94,
            "choice": ch94,
            "runtime_profile_v94": prof94,
            "regression_v94": reg94,
            "promotion_verdict_v94": ver94,
            "five_seed_score_separate": five_seed_rows,
        }),
    );

    // 2. Evidence reconciliation (V9.3 historical vs V9.4 replay vs V9.4 winner)
    let v93_verdict: Value = read_json("data/audit/v9/v9.3-promotion-verdict.json");
    write_pretty(
        "data/audit/v9/v9.5-evidence-reconciliation.json",
        &json!({
            "schema": 1,
            "reconciliations": [
                {
                    "metric": "Noul four-state accuracy on v9_3_reasoning_suite (78 rows)",
                    "v93_historical": v93_verdict["noul_metrics"]["v93_4state"],
                    "v94_replay_of_v93_dim96_seed11": noul_93["eval_78_4state"]["rate"],
                    "v94_winner": noul_94["eval_78_4state"]["rate"],
                    "root_cause": "V9.4 replaced the shared quantity.rs engine inside noul_v93.rs, fixing policy-bound false conflicts on v93r-noul-eval-0149..0158 (quantity 2/10 -> 10/10, lifting total 44/78 -> 50/78)."
                },
                {
                    "metric": "Noul Macro F1 & Conflicting precision",
                    "v93_historical_macro_f1": v93_verdict["noul_metrics"]["macro_f1"],
                    "v94_replay_macro_f1": noul_93["macro_f1"],
                    "v94_winner_macro_f1": noul_94["macro_f1"],
                    "root_cause": "Eliminating 6 false quantity conflicts cut CONFLICTING_EVIDENCE FPs from 11 -> 5 while holding 3/8 TP recall."
                },
                {
                    "metric": "Choice v93_dim96_seed11 replay drift",
                    "v93_historical": {
                        "banking77_cr": v93_verdict["choice_metrics"]["b77_cr"],
                        "banking77_mfar": v93_verdict["choice_metrics"]["b77_far"],
                        "clinc150_cr": v93_verdict["choice_metrics"]["clinc_cr"],
                        "legacy_en_cr": v93_verdict["choice_metrics"]["legacy_en_cr"],
                        "legacy_pt_cr": v93_verdict["choice_metrics"]["legacy_pt_cr"]
                    },
                    "v94_replay_of_v93_dim96_seed11": {
                        "banking77_top1": ch93["banking77"]["top1"]["rate"],
                        "banking77_cr": ch93["banking77"]["correct_resolution"]["rate"],
                        "banking77_mfar": ch93["banking77"]["missing_far"]["rate"],
                        "clinc150_cr": ch93["clinc150"]["correct_resolution"]["rate"],
                        "legacy_en_cr": ch93["legacy_en"]["correct_resolution"]["rate"],
                        "legacy_pt_cr": ch93["legacy_pt-BR"]["correct_resolution"]["rate"]
                    },
                    "root_cause": "V9.4 expanded concept_lexicon.rs with dismissive_blame and declined_unresolved, which altered sparse R0/expanded token counts on frozen v93_dim96_seed11 replay."
                },
                {
                    "metric": "Exact single-seed v94_dim96_seed11 vs five-seed mean separation",
                    "v94_dim96_seed11_exact": score_metrics["accepted_exact"],
                    "five_seed_reported_in_v94": "57.07% +- 1.83% across seeds [11, 23, 37, 51, 71]",
                    "note": "Primary candidate v94_dim96_seed11 single-seed numbers and five-seed aggregates are tracked strictly separately."
                }
            ]
        }),
    );

    // 3. Score Acceptance Exception Pre-Fix Measurement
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
        ("gibberish_premise_prefix", "Premise: bananas orbit galaxies on Tuesday || Hypothesis: unrelated astronomy"),
        ("unrelated_weather_plain", "The sunny coastal breeze brought mild temperatures across northern beaches."),
        ("unrelated_weather_premise_prefix", "Premise: The sunny coastal breeze brought mild temperatures || Hypothesis: Beaches were warm today."),
        ("fake_pt_stopword_en_rubric", "nao para com bananas galaxies Tuesday orbit"),
        ("valid_unrelated_pt_on_en_rubric", "A receita de bolo de chocolate leva tres ovos e farinha de trigo com leite."),
        ("genuine_en_outage_plain", "Major outage blocking orders across checkout."),
        ("genuine_en_outage_premise_prefix", "Premise: Major outage blocking orders across checkout || Hypothesis: severe outage blocking customer orders"),
        ("equiv_assin_no_prefix", "Uma crianca esta brincando na grama verde. | Um menino brinca no gramado."),
        ("equiv_assin_with_prefix", "Premise: Uma crianca esta brincando na grama verde. || Hypothesis: Um menino brinca no gramado."),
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

    write_pretty(
        "data/audit/v9/v9.5-score-acceptance-audit.json",
        &json!({
            "schema": 1,
            "pre_fix_v94": {
                "score_suite_eval": score_metrics,
                "assin2_sts_with_premise_prefix": assin_sts_prefixed,
                "assin2_sts_without_premise_prefix": assin_sts_unprefixed,
                "adversarial_probes_on_incident_rubric": adv_results,
            }
        }),
    );

    println!("V9.5 Phase A pre-fix audit written cleanly.");
}
