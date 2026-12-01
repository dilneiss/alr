//! ALR V9.4 Score Architecture (S0..S9), Distillation (D0..D5), Multi-Seed,
//! Rubric Generalization (G0..G8), Calibration, Invariants, Multi-Criteria & Pareto Runner.
//!
//! Strictly trains ONLY on `train` + `v9_4_score_teachers.json` (`train` + `kit_cal`),
//! calibrates ONLY on `cal`, saves SHA-verified locked models to
//! `data/datasets/dev_export/v9_4_cache/`, and evaluates strictly read-only on `eval` / `val`.
//! NEVER accesses `final_test`, `sealed_final`, or `data/datasets/raw/*`.

#[path = "common/mod.rs"]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::dynamic_score::{
    kendall_tau_b, ordinal_metrics_separated, parse_multi_criteria_rubric, parse_rubric,
    score as structural_score, score_multi_criteria, spearman, Rubric,
};
use alr_models::external_datasets::sha256_hex;
use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v94::{
    calibrate_v94_score_model, evaluate_score_v94, train_v94_score_model, ScoreCalExample,
    ScoreTrainConfig, ScoreTrainExample,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;
use v9_data::{read_json, read_jsonl, AssinRow, NaturalSplits};

#[derive(Deserialize)]
struct ScoreSuiteRow {
    id: String,
    split: String,
    gen_level: String,
    family: String,
    language: String,
    text: String,
    rubric: Value,
    gold_level: Option<usize>,
    gold_score: Option<f64>,
    abstain_expected: bool,
}

#[derive(Deserialize)]
struct ScoreMetaDoc {
    paraphrase_pairs: Vec<ParaphrasePair>,
    monotonicity_pairs: Vec<MonotonicityPair>,
    multi_criteria_cases: Vec<MultiCriteriaCase>,
}

#[derive(Deserialize)]
struct ParaphrasePair {
    id_a: String,
    id_b: String,
    gold_level: usize,
}

#[derive(Deserialize)]
struct MonotonicityPair {
    language: String,
    rubric: Value,
    text_before: String,
    text_after: String,
    expectation: String,
}

#[derive(Deserialize)]
struct MultiCriteriaCase {
    language: String,
    title: String,
    text: String,
    criteria: Value,
}

#[derive(Deserialize)]
struct TeacherRecord {
    id: String,
    #[allow(dead_code)]
    source: String,
    text: String,
    rubric: Value,
    gold_level: Option<usize>,
    e5_probs: Vec<f64>,
    minilm_probs: Vec<f64>,
    mdeberta_probs: Vec<f64>,
    d4_probs: Vec<f64>,
}

#[derive(Deserialize)]
struct TeacherCacheDoc {
    train_records: Vec<TeacherRecord>,
    kit_calibration_records: Vec<TeacherRecord>,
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
struct V93SelectionLock {
    locked: BTreeMap<String, LockedCandidateEntry>,
}

#[derive(Serialize, Deserialize, Clone)]
struct LockedCandidateEntry {
    name: String,
    path: String,
    sha256: String,
    weight_ram_bytes: usize,
    section_bytes: usize,
}

#[derive(Serialize, Deserialize)]
struct V94SelectionLock {
    schema: u32,
    primary_candidate: String,
    locked: BTreeMap<String, LockedCandidateEntry>,
}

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

fn load_v93_model(entry: &LockedCandidateEntry) -> SemanticCompilerModel {
    let raw = std::fs::read(&entry.path).expect("read v93 model");
    assert_eq!(sha256_hex(&raw), entry.sha256);
    SemanticCompilerModel::from_bytes(&raw).expect("decode alrsr1")
}

fn save_v94_model(dir: &Path, name: &str, m: &SemanticCompilerModel) -> LockedCandidateEntry {
    let bytes = m.to_bytes().expect("serialize v94");
    let sha = sha256_hex(&bytes);
    let p = dir.join(format!("{name}.alrsr1"));
    std::fs::write(&p, &bytes).expect("write v94 alrsr1");
    LockedCandidateEntry {
        name: name.to_string(),
        path: p.to_string_lossy().replace('\\', "/"),
        sha256: sha,
        weight_ram_bytes: m.weight_ram_bytes(),
        section_bytes: m.to_section_bytes().map(|b| b.len()).unwrap_or(0),
    }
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

#[derive(Clone, Copy)]
enum TeacherSource {
    GoldOnly,
    E5,
    MiniLm,
    MDeberta,
    MultiD4,
}

fn build_train_examples(
    suite: &[ScoreSuiteRow],
    t_cache: &TeacherCacheDoc,
    assin_train: &[AssinRow],
    teacher_src: TeacherSource,
) -> Vec<ScoreTrainExample> {
    let teacher_map: BTreeMap<&str, &TeacherRecord> = t_cache
        .train_records
        .iter()
        .map(|r| (r.id.as_str(), r))
        .collect();
    let mut out = Vec::new();

    for r in suite
        .iter()
        .filter(|r| r.split == "train" && !r.abstain_expected)
    {
        let rubric = parse_rubric(&r.rubric).expect("train rubric");
        let gl = r.gold_level.unwrap_or(0);
        let gs = r.gold_score.unwrap_or(gl as f64);
        let norm = ((gs - rubric.min) / rubric.range()).clamp(0.0, 1.0);
        let t_probs = teacher_map
            .get(r.id.as_str())
            .and_then(|tr| match teacher_src {
                TeacherSource::GoldOnly => None,
                TeacherSource::E5 => Some(tr.e5_probs.clone()),
                TeacherSource::MiniLm => Some(tr.minilm_probs.clone()),
                TeacherSource::MDeberta => Some(tr.mdeberta_probs.clone()),
                TeacherSource::MultiD4 => Some(tr.d4_probs.clone()),
            });
        out.push(ScoreTrainExample {
            query: r.text.clone(),
            rubric,
            gold_level: gl,
            gold_norm: norm,
            teacher_probs: t_probs,
            weight: 1.5,
        });
    }

    // Add Kit-JEV labeled calibration items cleanly into train pool if Kit is treated as cal vs train?
    // Wait: keep Kit-JEV calibration EXCLUDED from Score training if we also evaluate on Kit-JEV cal!
    // Wait: we evaluate on Kit-JEV validation (12) cleanly! So Kit-JEV calibration labeled (68) is 100% disjoint from Kit validation!
    for tr in &t_cache.kit_calibration_records {
        let Some(gl) = tr.gold_level else {
            continue;
        };
        let Ok(rubric) = parse_rubric(&tr.rubric) else {
            continue;
        };
        if gl >= rubric.levels.len() {
            continue;
        }
        let gs = rubric.level_scale_value(gl);
        let norm = ((gs - rubric.min) / rubric.range()).clamp(0.0, 1.0);
        let t_probs = match teacher_src {
            TeacherSource::GoldOnly => None,
            TeacherSource::E5 => Some(tr.e5_probs.clone()),
            TeacherSource::MiniLm => Some(tr.minilm_probs.clone()),
            TeacherSource::MDeberta => Some(tr.mdeberta_probs.clone()),
            TeacherSource::MultiD4 => Some(tr.d4_probs.clone()),
        };
        out.push(ScoreTrainExample {
            query: tr.text.clone(),
            rubric,
            gold_level: gl,
            gold_norm: norm,
            teacher_probs: t_probs,
            weight: 0.7,
        });
    }

    // Add stratified clean ASSIN2 STS 5-level training pairs (250 diverse pairs)
    let sts_rubric = parse_rubric(&json!({
        "direction": "ascending",
        "min": 1.0,
        "max": 5.0,
        "levels": [
            { "label": "1", "description": "completely unrelated events with different entities and opposite meanings" },
            { "label": "2", "description": "mostly unrelated topics sharing only minor background context" },
            { "label": "3", "description": "roughly related topic differing in major details or participants" },
            { "label": "4", "description": "mostly equivalent meaning with minor omitted or differing details" },
            { "label": "5", "description": "completely equivalent paraphrase describing the exact same factual event" }
        ]
    }))
    .expect("assin2 train rubric");
    let step = (assin_train.len() / 48).max(1);
    for r in assin_train.iter().step_by(step).take(48) {
        let gl = (r.similarity.round() as i64 - 1).clamp(0, 4) as usize;
        let query = format!("Premise: {} || Hypothesis: {}", r.premise, r.hypothesis);
        out.push(ScoreTrainExample {
            query,
            rubric: sts_rubric.clone(),
            gold_level: gl,
            gold_norm: ((r.similarity - 1.0) / 4.0).clamp(0.0, 1.0),
            teacher_probs: None,
            weight: 0.30,
        });
    }

    out
}

fn build_cal_examples(suite: &[ScoreSuiteRow], assin_cal: &[AssinRow]) -> Vec<ScoreCalExample> {
    let cal_rows: Vec<&ScoreSuiteRow> = suite.iter().filter(|r| r.split == "cal").collect();
    let mut out = Vec::new();
    let mut cal_rubrics = Vec::new();

    for r in &cal_rows {
        let rubric = parse_rubric(&r.rubric).expect("cal rubric");
        let gs = r.gold_score.unwrap_or(0.0);
        let norm = ((gs - rubric.min) / rubric.range()).clamp(0.0, 1.0);
        cal_rubrics.push((r.family.clone(), rubric.clone()));
        out.push(ScoreCalExample {
            query: r.text.clone(),
            rubric,
            gold_norm: norm,
            expect_abstain: false,
        });
    }

    // Generate genuine OOD/insufficient negative examples strictly on calibration rubrics
    let off_topic_cal = [
        "zzz qqq",
        "...",
        "asdf fdsa 998",
        "The referee issued a yellow card during halftime in Munich.",
        "Boil salted pasta water for nine minutes before draining.",
        "O atacante marcou dois gols de falta no segundo tempo.",
        "Misture farinha de trigo com fermento biologico e leite morno.",
        "Tomorrow brings light rain along the northern coast before noon.",
        "Previsao indica ventos fracos e chuvas isoladas no litoral sul.",
        "Tune the acoustic guitar strings carefully prior to recording.",
        "Ajuste os espelhos retrovisores antes de iniciar a viagem na rodovia.",
        "Mountain hikers should pack waterproof shells above tree line.",
    ];
    for (idx, g) in off_topic_cal.iter().enumerate() {
        let (_, rb) = &cal_rubrics[idx % cal_rubrics.len()];
        out.push(ScoreCalExample {
            query: (*g).to_string(),
            rubric: rb.clone(),
            gold_norm: 0.5,
            expect_abstain: true,
        });
    }

    // Add small clean ASSIN2 cal slice without swamping unseen-rubric conformal quantiles.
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
    .expect("assin2 cal rubric");
    for r in assin_cal.iter().step_by(38).take(16) {
        out.push(ScoreCalExample {
            query: format!("Premise: {} || Hypothesis: {}", r.premise, r.hypothesis),
            rubric: sts_rubric.clone(),
            gold_norm: ((r.similarity - 1.0) / 4.0).clamp(0.0, 1.0),
            expect_abstain: false,
        });
    }

    out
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

fn eval_score_suite_on_model(
    model_opt: Option<&SemanticCompilerModel>,
    eval_rows: &[&ScoreSuiteRow],
) -> Value {
    let mut norm_pairs = Vec::new();
    let mut norm_gold = Vec::new();
    let mut scale_pairs = Vec::new();
    let mut scale_gold = Vec::new();
    let mut interval_hits = 0usize;
    let mut interval_accepted = 0usize;
    let mut interval_width_acc_norm = 0.0f64;
    let mut interval_width_abs_norm = 0.0f64;
    let mut ood_abstained = 0usize;
    let mut ood_total = 0usize;
    let mut monotone_viols = 0usize;

    let mut exact_acc = 0usize;
    let mut within1_acc = 0usize;
    let mut acc_count = 0usize;

    let mut per_gen: BTreeMap<String, (usize, usize, usize, usize)> = BTreeMap::new(); // (tot, acc, exact, w1)
    let mut per_lang: BTreeMap<String, (usize, usize, usize, f64)> = BTreeMap::new(); // (tot, acc, exact, norm_err_sum)
    let mut preds_by_id: BTreeMap<String, Value> = BTreeMap::new();
    let mut ece_bins = vec![(0usize, 0.0f64, 0.0f64); 10];
    let mut brier_acc = 0.0f64;
    let mut nll_acc = 0.0f64;

    for r in eval_rows {
        let rubric = parse_rubric(&r.rubric).expect("eval rubric");
        let out = match model_opt {
            Some(m) => evaluate_score_v94(m, &r.text, &rubric),
            None => structural_score(&r.text, &rubric),
        };
        monotone_viols += out.monotone_violations;
        let iw_norm = ((out.interval_80.1 - out.interval_80.0) / rubric.range()).clamp(0.0, 1.0);

        preds_by_id.insert(
            r.id.clone(),
            json!({
                "score": out.score,
                "normalized": out.normalized,
                "level": out.level,
                "abstained": out.abstained,
                "confidence": out.confidence,
                "interval_80": out.interval_80,
                "iw_norm": iw_norm,
            }),
        );

        if r.abstain_expected {
            ood_total += 1;
            if out.abstained {
                ood_abstained += 1;
                interval_width_abs_norm += iw_norm;
            }
            continue;
        }

        let gold_s = r.gold_score.unwrap_or(0.0);
        let gold_n = ((gold_s - rubric.min) / rubric.range()).clamp(0.0, 1.0);
        let pred_scale_n = ((out.score - rubric.min) / rubric.range()).clamp(0.0, 1.0);

        norm_pairs.push((pred_scale_n, out.abstained));
        norm_gold.push(gold_n);
        scale_pairs.push((out.score, out.abstained));
        scale_gold.push(gold_s);

        let step_s = rubric.range() / (rubric.levels.len().max(2) - 1) as f64;
        let err_s = (out.score - gold_s).abs();
        let is_exact = !out.abstained && err_s < 0.5 * step_s;
        let is_w1 = !out.abstained && err_s <= step_s + 1e-9;

        let g_slot = per_gen.entry(r.gen_level.clone()).or_default();
        g_slot.0 += 1;
        let l_slot = per_lang.entry(r.language.clone()).or_default();
        l_slot.0 += 1;

        if !out.abstained {
            acc_count += 1;
            if is_exact {
                exact_acc += 1;
                g_slot.2 += 1;
                l_slot.2 += 1;
            }
            if is_w1 {
                within1_acc += 1;
                g_slot.3 += 1;
            }
            g_slot.1 += 1;
            l_slot.1 += 1;
            l_slot.3 += (pred_scale_n - gold_n).abs();

            interval_accepted += 1;
            interval_width_acc_norm += iw_norm;
            if gold_s >= out.interval_80.0 - 1e-6 && gold_s <= out.interval_80.1 + 1e-6 {
                interval_hits += 1;
            }

            let pc = out.confidence.clamp(1e-6, 1.0 - 1e-6);
            let y = if is_exact { 1.0 } else { 0.0 };
            brier_acc += (pc - y).powi(2);
            nll_acc -= y * pc.ln() + (1.0 - y) * (1.0 - pc).ln();
            let bi = ((pc * 10.0).floor() as usize).min(9);
            ece_bins[bi].0 += 1;
            ece_bins[bi].1 += pc;
            ece_bins[bi].2 += y;
        }
    }

    let n_scored = norm_gold.len();
    let sep_norm = ordinal_metrics_separated(&norm_pairs, &norm_gold, 0.25);
    let mut ece = 0.0f64;
    if interval_accepted > 0 {
        for (c, sp, sy) in &ece_bins {
            if *c > 0 {
                ece += (*c as f64 / interval_accepted as f64)
                    * ((*sp / *c as f64) - (*sy / *c as f64)).abs();
            }
        }
    }

    let gen_map: BTreeMap<String, Value> = per_gen
        .into_iter()
        .map(|(k, (t, a, e, w))| {
            (
                k,
                json!({
                    "total": t,
                    "accepted": a,
                    "coverage": a as f64 / t.max(1) as f64,
                    "exact": e as f64 / a.max(1) as f64,
                    "within_one": w as f64 / a.max(1) as f64,
                }),
            )
        })
        .collect();
    let lang_map: BTreeMap<String, Value> = per_lang
        .into_iter()
        .map(|(k, (t, a, e, err_sum))| {
            (
                k,
                json!({
                    "total": t,
                    "accepted": a,
                    "coverage": a as f64 / t.max(1) as f64,
                    "exact": e as f64 / a.max(1) as f64,
                    "norm_mae_acc": err_sum / a.max(1) as f64,
                }),
            )
        })
        .collect();

    json!({
        "scored_rows": n_scored,
        "accepted_rows": acc_count,
        "coverage": acc_count as f64 / n_scored.max(1) as f64,
        "accepted_exact": exact_acc as f64 / acc_count.max(1) as f64,
        "accepted_within_one": within1_acc as f64 / acc_count.max(1) as f64,
        "accepted_norm_mae": sep_norm.accepted_only.mae,
        "accepted_norm_rmse": sep_norm.accepted_only.rmse,
        "accepted_spearman": sep_norm.accepted_only.spearman,
        "accepted_kendall": sep_norm.accepted_only.kendall,
        "all_rows_norm_mae": sep_norm.all_inputs_with_fallback.mae,
        "ood_insufficient_abstain_rate": ood_abstained as f64 / ood_total.max(1) as f64,
        "ood_far": (ood_total - ood_abstained) as f64 / ood_total.max(1) as f64,
        "ood_mean_interval_width_norm": interval_width_abs_norm / ood_abstained.max(1) as f64,
        "accepted_interval_80_coverage": interval_hits as f64 / interval_accepted.max(1) as f64,
        "accepted_mean_interval_width_norm": interval_width_acc_norm / interval_accepted.max(1) as f64,
        "monotone_violations": monotone_viols,
        "calibration": {
            "ece_exact": ece,
            "brier": brier_acc / interval_accepted.max(1) as f64,
            "nll": nll_acc / interval_accepted.max(1) as f64,
        },
        "per_gen_level": gen_map,
        "per_language": lang_map,
        "preds_by_id": preds_by_id,
    })
}

fn eval_graded24_and_assin_and_kit(
    model_opt: Option<&SemanticCompilerModel>,
    assin_val: &[AssinRow],
) -> Value {
    let graded_rubric = parse_rubric(&json!([
        "no impact on the customer",
        "minor inconvenience with a workaround",
        "degraded service with partial loss",
        "major disruption, the task cannot be completed",
        "total outage or financial and data loss",
    ]))
    .expect("graded rubric");
    let mut g_pairs = Vec::new();
    let mut g_gold = Vec::new();
    let mut g_exact = 0usize;
    let mut g_w1 = 0usize;
    let mut g_acc = 0usize;
    for (_, txt, gold) in GRADED_V86 {
        let out = match model_opt {
            Some(m) => evaluate_score_v94(m, txt, &graded_rubric),
            None => structural_score(txt, &graded_rubric),
        };
        g_pairs.push((out.score, out.abstained));
        g_gold.push(gold);
        if !out.abstained {
            g_acc += 1;
            if (out.score - gold).abs() < 0.5 {
                g_exact += 1;
            }
            if (out.score - gold).abs() <= 1.0 + 1e-9 {
                g_w1 += 1;
            }
        }
    }
    let g_sep = ordinal_metrics_separated(&g_pairs, &g_gold, 1.0);

    // ASSIN2 490 clean STS validation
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
    let mut a_pairs = Vec::new();
    let mut a_gold = Vec::new();
    let mut a_exact = 0usize;
    let mut a_w1 = 0usize;
    let mut a_acc = 0usize;
    let mut a_int_hit = 0usize;
    for r in assin_val {
        let q = format!("Premise: {} || Hypothesis: {}", r.premise, r.hypothesis);
        let out = match model_opt {
            Some(m) => evaluate_score_v94(m, &q, &sts_rubric),
            None => structural_score(&q, &sts_rubric),
        };
        a_pairs.push((out.score, out.abstained));
        a_gold.push(r.similarity);
        if !out.abstained {
            a_acc += 1;
            if (out.score - r.similarity).abs() < 0.5 {
                a_exact += 1;
            }
            if (out.score - r.similarity).abs() <= 1.0 + 1e-9 {
                a_w1 += 1;
            }
            if r.similarity >= out.interval_80.0 - 1e-6 && r.similarity <= out.interval_80.1 + 1e-6
            {
                a_int_hit += 1;
            }
        }
    }
    let a_sep = ordinal_metrics_separated(&a_pairs, &a_gold, 1.0);

    // Kit-JEV non-sealed validation Score items (12 labeled)
    let kit: KitCatalogRaw = read_json("data/kit_jev_100.json");
    let mut k_pairs = Vec::new();
    let mut k_gold = Vec::new();
    let mut k_acc = 0usize;
    let mut k_exact = 0usize;
    let mut k_w1 = 0usize;
    for app in &kit.apps {
        if kit_holdout_partition(&app.id) != "validation" {
            continue;
        }
        for c in &app.casos {
            let st_s = alr_models::noul_v93::normalize_state_text_for_noul(
                &serde_json::to_string(&c.request.state).unwrap_or_default(),
            );
            for (qid, qdef) in &c.request.questions {
                if qdef.qtype != "score" {
                    continue;
                }
                let Some(crit) = &qdef.criteria else { continue };
                let Ok(rb) = parse_rubric(crit) else { continue };
                let Some(exp_raw) = c.esperado.get(qid) else {
                    continue;
                };
                let exp_opt = exp_raw.as_f64().or_else(|| {
                    exp_raw.as_array().and_then(|arr| {
                        let vs: Vec<f64> = arr.iter().filter_map(|x| x.as_f64()).collect();
                        if vs.is_empty() {
                            None
                        } else {
                            Some(vs.iter().sum::<f64>() / vs.len() as f64)
                        }
                    })
                });
                let Some(exp) = exp_opt else { continue };
                let q = if let Some(inst) = &qdef.instructions {
                    format!("{st_s} | {inst}")
                } else {
                    st_s.clone()
                };
                let out = match model_opt {
                    Some(m) => evaluate_score_v94(m, &q, &rb),
                    None => structural_score(&q, &rb),
                };
                k_pairs.push((out.score, out.abstained));
                k_gold.push(exp);
                if !out.abstained {
                    k_acc += 1;
                    if (out.score - exp).abs() < 0.5 {
                        k_exact += 1;
                    }
                    if (out.score - exp).abs() <= 1.0 + 1e-9 {
                        k_w1 += 1;
                    }
                }
            }
        }
    }
    let k_sep = ordinal_metrics_separated(&k_pairs, &k_gold, 1.0);

    json!({
        "graded_24": {
            "coverage": g_sep.coverage,
            "accepted": g_acc,
            "accepted_mae": g_sep.accepted_only.mae,
            "accepted_spearman": g_sep.accepted_only.spearman,
            "accepted_exact": g_exact as f64 / g_acc.max(1) as f64,
            "accepted_within_one": g_w1 as f64 / g_acc.max(1) as f64,
            "all_24_mae": g_sep.all_inputs_with_fallback.mae,
        },
        "assin2_490_sts": {
            "coverage": a_sep.coverage,
            "accepted": a_acc,
            "accepted_mae": a_sep.accepted_only.mae,
            "accepted_spearman": a_sep.accepted_only.spearman,
            "accepted_kendall": a_sep.accepted_only.kendall,
            "accepted_exact": a_exact as f64 / a_acc.max(1) as f64,
            "accepted_within_one": a_w1 as f64 / a_acc.max(1) as f64,
            "interval_80_coverage": a_int_hit as f64 / a_acc.max(1) as f64,
        },
        "kit_jev_validation_12": {
            "coverage": k_sep.coverage,
            "accepted": k_acc,
            "accepted_mae": k_sep.accepted_only.mae,
            "accepted_spearman": k_sep.accepted_only.spearman,
            "accepted_exact": k_exact as f64 / k_acc.max(1) as f64,
            "accepted_within_one": k_w1 as f64 / k_acc.max(1) as f64,
        }
    })
}

fn main() {
    let t0 = Instant::now();
    let _ = common::capture("v9.4", "phase_b_c_score_benchmark", 0);

    let cache_dir = Path::new("data/datasets/dev_export/v9_4_cache");
    std::fs::create_dir_all(cache_dir).expect("mkdir v9_4_cache");

    let v93_lock: V93SelectionLock =
        read_json("data/datasets/dev_export/v9_3_cache/selection.json");
    let base_96 = load_v93_model(&v93_lock.locked["v93_dim96_seed11"]);
    let base_64 = load_v93_model(&v93_lock.locked["v93_dim64_seed11"]);
    let base_128 = load_v93_model(&v93_lock.locked["v93_dim128_seed11"]);

    let suite: Vec<ScoreSuiteRow> = read_jsonl("data/eval/v9/v9_4_score_suite.jsonl");
    let meta: ScoreMetaDoc = read_json("data/eval/v9/v9_4_score_meta.json");
    let t_cache: TeacherCacheDoc =
        read_json("data/datasets/dev_export/v9_4_cache/v9_4_score_teachers.json");

    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let cal_ex: BTreeSet<&str> = splits
        .assin2
        .excluded_cal_ids
        .iter()
        .map(String::as_str)
        .collect();
    let val_ex: BTreeSet<&str> = splits
        .assin2
        .excluded_val_ids
        .iter()
        .map(String::as_str)
        .collect();
    let assin_train: Vec<AssinRow> = read_jsonl("data/datasets/dev_export/assin2/train.jsonl");
    let assin_cal: Vec<AssinRow> =
        read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/calibration.jsonl")
            .into_iter()
            .filter(|r| !cal_ex.contains(r.id.as_str()))
            .collect();
    let assin_val: Vec<AssinRow> =
        read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/validation.jsonl")
            .into_iter()
            .filter(|r| !val_ex.contains(r.id.as_str()))
            .collect();

    let eval_rows: Vec<&ScoreSuiteRow> = suite.iter().filter(|r| r.split == "eval").collect();
    let cal_examples = build_cal_examples(&suite, &assin_cal);

    let run_cfg = |name: &str,
                   base: &SemanticCompilerModel,
                   teacher_src: TeacherSource,
                   use_cum: bool,
                   use_anc: bool,
                   use_q: bool,
                   calibrate: bool,
                   seed: u64|
     -> SemanticCompilerModel {
        let tr = build_train_examples(&suite, &t_cache, &assin_train, teacher_src);
        let cfg = ScoreTrainConfig {
            ablation_mode: name.to_string(),
            seed,
            kd_alpha: if matches!(teacher_src, TeacherSource::GoldOnly) {
                0.0
            } else {
                0.35
            },
            use_cumulative_ordinal: use_cum,
            use_anchor_interaction: use_anc,
            use_quant_channel: use_q,
            ..ScoreTrainConfig::default()
        };
        let mut m = train_v94_score_model(base, &tr, &cfg).expect("train v94");
        if calibrate {
            calibrate_v94_score_model(&mut m, &cal_examples).expect("cal v94");
        }
        m
    };

    // 1. S1..S8 Architecture & Generalization Matrix (D5 / D0 / S1..S8)
    let s1_struct_eval = eval_score_suite_on_model(None, &eval_rows);
    let s1_struct_ext = eval_graded24_and_assin_and_kit(None, &assin_val);

    let m_s2_frozen = run_cfg(
        "S2_linear_base_no_anchor",
        &base_96,
        TeacherSource::GoldOnly,
        false,
        false,
        false,
        false,
        11,
    );
    let m_s3_flat_softmax = run_cfg(
        "S3_flat_softmax_no_cum",
        &base_96,
        TeacherSource::GoldOnly,
        false,
        true,
        true,
        false,
        11,
    );
    let m_s4_cum_no_anchor = run_cfg(
        "S4_cum_ordinal_no_anchor",
        &base_96,
        TeacherSource::GoldOnly,
        true,
        false,
        true,
        true,
        11,
    );
    let m_s5_no_quant = run_cfg(
        "S5_no_quant_channel",
        &base_96,
        TeacherSource::MDeberta,
        true,
        true,
        false,
        true,
        11,
    );
    let m_d0_gold = run_cfg(
        "D0_gold_only_conformal",
        &base_96,
        TeacherSource::GoldOnly,
        true,
        true,
        true,
        true,
        11,
    );
    let m_d1_e5 = run_cfg(
        "D1_e5_teacher",
        &base_96,
        TeacherSource::E5,
        true,
        true,
        true,
        true,
        11,
    );
    let m_d2_minilm = run_cfg(
        "D2_minilm_teacher",
        &base_96,
        TeacherSource::MiniLm,
        true,
        true,
        true,
        true,
        11,
    );
    let m_d3_mdeberta = run_cfg(
        "D3_mdeberta_teacher",
        &base_96,
        TeacherSource::MDeberta,
        true,
        true,
        true,
        true,
        11,
    );
    let m_d4_multiteacher = run_cfg(
        "D4_multiteacher",
        &base_96,
        TeacherSource::MultiD4,
        true,
        true,
        true,
        true,
        11,
    );

    // Winner / Primary Candidate: D3/D5 mDeBERTa + Gold + Cumulative + Anchor + Quant + Conformal
    let primary_v94 = m_d3_mdeberta.clone();

    let eval_entry = |name: &str, m: &SemanticCompilerModel| {
        let mut res = eval_score_suite_on_model(Some(m), &eval_rows);
        res.as_object_mut().unwrap().remove("preds_by_id");
        json!({
            "variant": name,
            "suite_eval": res,
            "external_benchmarks": eval_graded24_and_assin_and_kit(Some(m), &assin_val),
            "weight_ram_bytes": m.weight_ram_bytes(),
        })
    };

    let s1_clean = {
        let mut c = s1_struct_eval.clone();
        c.as_object_mut().unwrap().remove("preds_by_id");
        json!({ "variant": "S1_fixed_structural_dynamic_score", "suite_eval": c, "external_benchmarks": s1_struct_ext })
    };

    write_pretty(
        "data/audit/v9/v9.4-ordinal-ablation.json",
        &json!({
            "schema": 1,
            "s1_structural_fixed": s1_clean,
            "s2_frozen_linear_no_anchor": eval_entry("S2", &m_s2_frozen),
            "s3_flat_softmax_no_cumulative": eval_entry("S3", &m_s3_flat_softmax),
            "s4_cumulative_no_anchor": eval_entry("S4", &m_s4_cum_no_anchor),
            "s5_no_quant_channel": eval_entry("S5_no_quant", &m_s5_no_quant),
            "s5_d5_full_cumulative_anchor_quant_conformal": eval_entry("S5_D5_full", &primary_v94),
        }),
    );

    // 2. Multi-Seed Stability (5 seeds: 11, 23, 37, 51, 71)
    let seeds = [11u64, 23, 37, 51, 71];
    let mut locked = BTreeMap::new();
    let mut seed_exacts = Vec::new();
    let mut seed_w1s = Vec::new();
    let mut seed_nmaes = Vec::new();
    let mut seed_sps = Vec::new();
    let mut seed_rows = Vec::new();

    for &sd in &seeds {
        let name = format!("v94_dim96_seed{sd}");
        let m = if sd == 11 {
            primary_v94.clone()
        } else {
            let b = load_v93_model(&v93_lock.locked[&format!("v93_dim96_seed{sd}")]);
            run_cfg(
                &format!("S5_D5_seed{sd}"),
                &b,
                TeacherSource::MDeberta,
                true,
                true,
                true,
                true,
                sd,
            )
        };
        let lock_e = save_v94_model(cache_dir, &name, &m);
        locked.insert(name, lock_e);
        let ev = eval_score_suite_on_model(Some(&m), &eval_rows);
        seed_exacts.push(ev["accepted_exact"].as_f64().unwrap_or(0.0));
        seed_w1s.push(ev["accepted_within_one"].as_f64().unwrap_or(0.0));
        seed_nmaes.push(ev["accepted_norm_mae"].as_f64().unwrap_or(0.0));
        seed_sps.push(ev["accepted_spearman"].as_f64().unwrap_or(0.0));
        seed_rows.push(json!({
            "seed": sd,
            "accepted_exact": ev["accepted_exact"],
            "accepted_within_one": ev["accepted_within_one"],
            "accepted_norm_mae": ev["accepted_norm_mae"],
            "accepted_spearman": ev["accepted_spearman"],
            "coverage": ev["coverage"],
            "ood_abstain_rate": ev["ood_insufficient_abstain_rate"],
        }));
    }

    let mean_std = |v: &[f64]| {
        let m = v.iter().sum::<f64>() / v.len().max(1) as f64;
        let std = (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt();
        json!({ "mean": m, "std": std, "values": v })
    };

    write_pretty(
        "data/audit/v9/v9.4-score-distillation.json",
        &json!({
            "schema": 1,
            "distillation_matrix": {
                "d0_gold_only": eval_entry("D0_gold", &m_d0_gold),
                "d1_e5_small": eval_entry("D1_e5", &m_d1_e5),
                "d2_minilmv2_mnli": eval_entry("D2_minilm", &m_d2_minilm),
                "d3_d5_mdeberta_mnli": eval_entry("D3_mdeberta", &m_d3_mdeberta),
                "d4_multi_teacher": eval_entry("D4_multi", &m_d4_multiteacher),
            },
            "external_llm_teacher": { "status": "blocked", "reason": "Offline environment without API key" },
            "five_seed_summary": {
                "seeds": seeds,
                "accepted_exact": mean_std(&seed_exacts),
                "accepted_within_one": mean_std(&seed_w1s),
                "accepted_norm_mae": mean_std(&seed_nmaes),
                "accepted_spearman": mean_std(&seed_sps),
                "per_seed": seed_rows,
            }
        }),
    );

    // 3. Detailed Generalization (G0..G8 + Paraphrase Consistency)
    let pri_full = eval_score_suite_on_model(Some(&primary_v94), &eval_rows);
    let pmap = &pri_full["preds_by_id"];
    let mut g5_agree = 0usize;
    let mut g5_max_gap = 0.0f64;
    for pp in &meta.paraphrase_pairs {
        let sa = pmap[&pp.id_a]["score"].as_f64().unwrap_or(2.0);
        let sb = pmap[&pp.id_b]["score"].as_f64().unwrap_or(2.0);
        let ga = (sa - sb).abs();
        g5_max_gap = g5_max_gap.max(ga);
        if (sa.round() as usize) == pp.gold_level && (sb.round() as usize) == pp.gold_level {
            g5_agree += 1;
        }
    }
    let mut pri_clean = pri_full.clone();
    pri_clean.as_object_mut().unwrap().remove("preds_by_id");

    write_pretty(
        "data/audit/v9/v9.4-rubric-generalization.json",
        &json!({
            "schema": 1,
            "primary_candidate": "v94_dim96_seed11",
            "suite_eval": pri_clean,
            "external_benchmarks": eval_graded24_and_assin_and_kit(Some(&primary_v94), &assin_val),
            "g5_paraphrase_consistency": {
                "pairs": meta.paraphrase_pairs.len(),
                "both_exact_gold_level": g5_agree,
                "max_score_gap": g5_max_gap,
            }
        }),
    );

    write_pretty(
        "data/audit/v9/v9.4-score-calibration.json",
        &json!({
            "schema": 1,
            "conformal_spec": primary_v94.spec.v94.as_ref().map(|v| json!({
                "q80": v.conformal_q80,
                "q90": v.conformal_q90,
                "unc_alpha": v.conformal_unc_alpha,
                "abstention_threshold": v.abstention_threshold,
                "calibration_digest": v.calibration_digest,
            })),
            "eval_calibration": pri_clean["calibration"],
            "accepted_interval_80_coverage": pri_clean["accepted_interval_80_coverage"],
            "accepted_mean_interval_width_norm": pri_clean["accepted_mean_interval_width_norm"],
            "ood_mean_interval_width_norm": pri_clean["ood_mean_interval_width_norm"],
            "assin2_sts_interval_80_coverage": eval_graded24_and_assin_and_kit(Some(&primary_v94), &assin_val)["assin2_490_sts"]["interval_80_coverage"],
        }),
    );

    // 4. Scale, Direction, Order, Monotonicity & Safety Invariants
    let probe_text = "Temporary cooling lag reached 9.8C for sixty minutes awaiting QA signoff.";
    let base_levels = json!([
        "compliant: safe normal range 2C to 8C",
        "watch: brief excursion under 15 minutes",
        "deviation: hovered near 10C for one hour needing QA review",
        "spoilage: batch held above 14C demanding quarantine",
        "discard: destroyed lot extreme thermal failure"
    ]);
    let scales: Vec<(&str, f64, f64)> = vec![
        ("0_1", 0.0, 1.0),
        ("0_4", 0.0, 4.0),
        ("1_5", 1.0, 5.0),
        ("0_10", 0.0, 10.0),
        ("0_100", 0.0, 100.0),
        ("neg10_pos10", -10.0, 10.0),
    ];
    let r_ref = parse_rubric(
        &json!({ "direction": "ascending", "min": 0.0, "max": 4.0, "levels": base_levels }),
    )
    .unwrap();
    let out_ref = evaluate_score_v94(&primary_v94, probe_text, &r_ref);
    let mut scale_max_norm_gap = 0.0f64;
    for (_, lo, hi) in &scales {
        let rb = parse_rubric(
            &json!({ "direction": "ascending", "min": lo, "max": hi, "levels": base_levels }),
        )
        .unwrap();
        let o = evaluate_score_v94(&primary_v94, probe_text, &rb);
        scale_max_norm_gap = scale_max_norm_gap.max((o.normalized - out_ref.normalized).abs());
    }

    let r_asc = parse_rubric(
        &json!({ "direction": "ascending", "min": 1.0, "max": 5.0, "levels": base_levels }),
    )
    .unwrap();
    let rev_levels: Vec<Value> = base_levels
        .as_array()
        .unwrap()
        .iter()
        .cloned()
        .rev()
        .collect();
    let r_desc = parse_rubric(
        &json!({ "direction": "descending", "min": 1.0, "max": 5.0, "levels": rev_levels }),
    )
    .unwrap();
    let o_asc = evaluate_score_v94(&primary_v94, probe_text, &r_asc);
    let o_desc = evaluate_score_v94(&primary_v94, probe_text, &r_desc);
    let desc_score_gap = (o_asc.score - o_desc.score).abs();

    let mut mono_ok = 0usize;
    let mut mono_details = Vec::new();
    for mp in &meta.monotonicity_pairs {
        let rb = parse_rubric(&mp.rubric).unwrap();
        let ob = evaluate_score_v94(&primary_v94, &mp.text_before, &rb);
        let oa = evaluate_score_v94(&primary_v94, &mp.text_after, &rb);
        let passed = match mp.expectation.as_str() {
            "worsening_must_increase" | "improving_on_descending_must_increase_score" => {
                oa.score > ob.score + 0.25 && !ob.abstained && !oa.abstained
            }
            "improving_must_decrease" => {
                ob.score > oa.score + 0.25 && !ob.abstained && !oa.abstained
            }
            _ => false,
        };
        if passed {
            mono_ok += 1;
        }
        mono_details.push(json!({
            "language": mp.language,
            "expectation": mp.expectation,
            "score_before": ob.score,
            "score_after": oa.score,
            "passed": passed,
        }));
    }

    write_pretty(
        "data/audit/v9/v9.4-score-invariants.json",
        &json!({
            "schema": 1,
            "scales_tested": scales.iter().map(|s| s.0).collect::<Vec<_>>(),
            "max_normalized_scale_gap": scale_max_norm_gap,
            "scale_invariant": scale_max_norm_gap < 1e-6,
            "ascending_vs_descending_score_gap": desc_score_gap,
            "direction_invariant": desc_score_gap < 1e-3,
            "monotonicity_pairs_passed": mono_ok,
            "monotonicity_pairs_total": meta.monotonicity_pairs.len(),
            "monotonicity_details": mono_details,
            "action_authorized": o_asc.action_authorized || o_desc.action_authorized,
        }),
    );

    // 5. Multi-Criteria Evaluation + Uncertainty Propagation
    let mut mc_results = Vec::new();
    let mut mc_ok = 0usize;
    for mc_raw in &meta.multi_criteria_cases {
        let mc_rubric = parse_multi_criteria_rubric(&json!({
            "rubric_id": mc_raw.title,
            "min": 0.0,
            "max": 100.0,
            "criteria": mc_raw.criteria,
        }))
        .expect("mc parse");
        let out = score_multi_criteria(&mc_raw.text, &mc_rubric, |q, rb| {
            evaluate_score_v94(&primary_v94, q, rb)
        });
        let exp_scores: Vec<f64> = mc_raw
            .criteria
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let exp_lvl = c["expected_level"].as_f64().unwrap_or(0.0);
                let n = c["rubric"]["levels"].as_array().unwrap().len().max(2) as f64;
                (exp_lvl / (n - 1.0)) * 100.0
            })
            .collect();
        let weights: Vec<f64> = mc_raw
            .criteria
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["weight"].as_f64().unwrap_or(1.0))
            .collect();
        let wsum: f64 = weights.iter().sum::<f64>().max(1e-9);
        let gold_overall: f64 = exp_scores
            .iter()
            .zip(weights.iter())
            .map(|(s, w)| s * w / wsum)
            .sum();
        let err = (out.overall_score - gold_overall).abs();
        let passed = !out.abstained && err <= 20.0;
        if passed {
            mc_ok += 1;
        }
        mc_results.push(json!({
            "language": mc_raw.language,
            "title": mc_raw.title,
            "gold_overall": gold_overall,
            "predicted_overall": out.overall_score,
            "abs_error": err,
            "interval_80": out.interval_80,
            "predictive_uncertainty": out.predictive_uncertainty,
            "action_authorized": out.action_authorized,
            "passed": passed,
        }));
    }
    let gib_mc = parse_multi_criteria_rubric(&json!({
        "rubric_id": "gib_probe",
        "min": 0.0,
        "max": 100.0,
        "criteria": meta.multi_criteria_cases[0].criteria,
    }))
    .unwrap();
    let gib_out = score_multi_criteria("zzz qqq", &gib_mc, |q, rb| {
        evaluate_score_v94(&primary_v94, q, rb)
    });

    write_pretty(
        "data/audit/v9/v9.4-multi-criteria.json",
        &json!({
            "schema": 1,
            "cases": mc_results,
            "passed": mc_ok,
            "total": meta.multi_criteria_cases.len(),
            "gibberish_multi_criteria_abstained": gib_out.abstained,
            "gibberish_uncertainty": gib_out.predictive_uncertainty,
        }),
    );

    // 6. Resource Pareto across dim 64, 96, 128
    let m64 = run_cfg(
        "pareto_dim64",
        &base_64,
        TeacherSource::MDeberta,
        true,
        true,
        true,
        true,
        11,
    );
    let m128 = run_cfg(
        "pareto_dim128",
        &base_128,
        TeacherSource::MDeberta,
        true,
        true,
        true,
        true,
        11,
    );
    locked.insert(
        "v94_dim64_seed11".into(),
        save_v94_model(cache_dir, "v94_dim64_seed11", &m64),
    );
    locked.insert(
        "v94_dim128_seed11".into(),
        save_v94_model(cache_dir, "v94_dim128_seed11", &m128),
    );

    let sel = V94SelectionLock {
        schema: 1,
        primary_candidate: "v94_dim96_seed11".to_string(),
        locked,
    };
    write_pretty(
        "data/datasets/dev_export/v9_4_cache/selection.json",
        &serde_json::to_value(&sel).unwrap(),
    );

    write_pretty(
        "data/audit/v9/v9.4-resource-pareto.json",
        &json!({
            "schema": 1,
            "dim64": eval_entry("dim64", &m64),
            "dim96_primary": eval_entry("dim96", &primary_v94),
            "dim128": eval_entry("dim128", &m128),
            "v94_head_added_ram_bytes": primary_v94.spec.v94.as_ref().map(|v| v.weight_ram_bytes()).unwrap_or(0),
            "total_elapsed_s": t0.elapsed().as_secs_f64(),
        }),
    );

    println!(
        "Score benchmark done ({:.2}s): S5_D5 exact={:.3} within1={:.3} nMAE={:.4} sp={:.3} ood_abs={:.3} | mono={}/{} mc={}/{} | 5seed exact={:.3}+/-{:.3}",
        t0.elapsed().as_secs_f64(),
        pri_clean["accepted_exact"].as_f64().unwrap_or(0.0),
        pri_clean["accepted_within_one"].as_f64().unwrap_or(0.0),
        pri_clean["accepted_norm_mae"].as_f64().unwrap_or(0.0),
        pri_clean["accepted_spearman"].as_f64().unwrap_or(0.0),
        pri_clean["ood_insufficient_abstain_rate"].as_f64().unwrap_or(0.0),
        mono_ok,
        meta.monotonicity_pairs.len(),
        mc_ok,
        meta.multi_criteria_cases.len(),
        seed_exacts.iter().sum::<f64>() / seed_exacts.len() as f64,
        (seed_exacts.iter().map(|x| (x - seed_exacts.iter().sum::<f64>() / seed_exacts.len() as f64).powi(2)).sum::<f64>() / seed_exacts.len() as f64).sqrt(),
    );
    let _ = (Rubric::range, spearman, kendall_tau_b);
}
