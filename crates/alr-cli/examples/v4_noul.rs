//! V4 Noul experiment: lexical baseline vs selective NLI escalation.
//!
//! The interesting question is not "does NLI beat the lexical engine on every
//! case" (it does not — see `docs/reports/v4-semantic-ablation.md`) but "does it
//! help exactly where the lexical engine abstains". That is measured directly:
//! the cascade only calls the model when the production engine returned the
//! abstention value (p = 0.5), and the extra decisions are scored separately.
//!
//! ```text
//! cargo run -p alr-cli --release --example v4_noul -- --out data/audit/v4-noul-nli.json
//! ```

use alr_cli::kit_jev::{load_catalog, KitCatalog};
use alr_cli::kit_split_v2::partition_of;
use alr_models::jev_playground::{JevAnswerOutput, JevQuestionInput, JevTypedJudgeEngine};
use alr_semantic::text::semantic_query_text;
use alr_semantic::{EntailmentBackend, EntailmentLabel, ModelStore, NliOnnxBackend};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Instant;

const PARTITIONS: [&str; 3] = ["dev", "calibration", "validation"];

struct Check {
    partition: &'static str,
    state: String,
    query: String,
    instructions: String,
    truth: bool,
}

#[derive(Serialize, Default, Clone)]
struct Counts {
    total: usize,
    decided: usize,
    correct: usize,
    tp: usize,
    fp: usize,
    fn_: usize,
    tn: usize,
    abstained: usize,
}

impl Counts {
    fn add(&mut self, predicted: Option<bool>, truth: bool) {
        self.total += 1;
        match predicted {
            None => self.abstained += 1,
            Some(p) => {
                self.decided += 1;
                if p == truth {
                    self.correct += 1;
                }
                match (p, truth) {
                    (true, true) => self.tp += 1,
                    (true, false) => self.fp += 1,
                    (false, true) => self.fn_ += 1,
                    (false, false) => self.tn += 1,
                }
            }
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "total": self.total,
            "decided": self.decided,
            "abstained": self.abstained,
            "correct": self.correct,
            "coverage": ratio(self.decided, self.total),
            "accuracy_on_decided": ratio(self.correct, self.decided),
            "raw_agreement": ratio(self.correct, self.total),
            "yes_precision": ratio(self.tp, self.tp + self.fp),
            "no_precision": ratio(self.tn, self.tn + self.fn_),
            "recall_yes": ratio(self.tp, self.tp + self.fn_),
            "recall_no": ratio(self.tn, self.tn + self.fp),
            "false_positives": self.fp,
            "false_negatives": self.fn_,
        })
    }
}

fn ratio(a: usize, b: usize) -> f64 {
    if b == 0 {
        0.0
    } else {
        a as f64 / b as f64
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = arg_value("--out").unwrap_or_else(|| "data/audit/v4-noul-nli.json".into());
    let catalog = load_catalog()?;
    let checks = collect(&catalog);
    println!("noul checks with a boolean key: {}", checks.len());

    let engine = JevTypedJudgeEngine::new();
    let store = ModelStore::from_env();
    let nli = NliOnnxBackend::load(&store, "minilmv2-l6-mnli", 8)?;
    let manifest = store.manifest("minilmv2-l6-mnli")?;
    println!("nli: {} labels={:?}", nli.model_id(), nli.labels());

    // Lexical baseline.
    let mut baseline: BTreeMap<&str, Counts> = BTreeMap::new();
    let mut rows = Vec::new();
    for check in &checks {
        let answer = engine.evaluate(&alr_models::jev_playground::JevDecisionRequest {
            model: "alr/typed-judge-1.13".into(),
            state: alr_models::jev_playground::JevState::Texto(check.state.clone()),
            questions: [(
                "q".to_string(),
                JevQuestionInput {
                    r#type: "noul".into(),
                    instructions: Some(check.instructions.clone()),
                    proposition: None,
                    criteria: None,
                    threshold: None,
                },
            )]
            .into_iter()
            .collect(),
        })?;
        let Some(JevAnswerOutput::Noul { noul }) = answer.answers.get("q") else {
            continue;
        };
        let predicted = if (*noul - 0.5).abs() < 1e-6 {
            None
        } else {
            Some(*noul >= 0.5)
        };
        baseline
            .entry(check.partition)
            .or_default()
            .add(predicted, check.truth);
        rows.push((check, predicted, *noul));
    }

    // Selective NLI escalation: only on lexical abstentions, aligned with `rows`.
    let started = Instant::now();
    let mut escalated: Vec<Option<(EntailmentLabel, f64)>> = vec![None; rows.len()];
    let mut escalated_rows: Vec<(&'static str, bool, EntailmentLabel, f64, f64)> = Vec::new();
    for (i, (check, predicted, _)) in rows.iter().enumerate() {
        if predicted.is_some() {
            continue;
        }
        let hypothesis = format!("Este pedido é sobre {}.", core(&check.instructions));
        let result = nli.infer(&check.query, &hypothesis)?;
        let p_e = result.probability(EntailmentLabel::Entailment);
        escalated[i] = Some((result.label, p_e));
        escalated_rows.push((check.partition, check.truth, result.label, p_e, 0.0));
    }
    let _nli_micros = started.elapsed().as_micros();

    // Threshold selected on dev only: the lowest threshold whose precision on the
    // escalated set is at least the lexical baseline's yes-precision.
    let baseline_dev = baseline.get("dev").cloned().unwrap_or_default();
    let baseline_yes_precision = ratio(baseline_dev.tp, baseline_dev.tp + baseline_dev.fp);
    let mut grid = Vec::new();
    for step in 1..=9 {
        let threshold = step as f64 / 10.0;
        let (tp, fp, tn, fn_) = score_escalation(&escalated_rows, threshold);
        grid.push(json!({
            "threshold": threshold,
            "escalated_yes_precision": ratio(tp, tp + fp),
            "escalated_no_precision": ratio(tn, tn + fn_),
            "escalated_decisions": tp + fp + tn + fn_,
        }));
    }
    let mut selected = 0.5;
    for step in 1..=9 {
        let threshold = step as f64 / 10.0;
        let (tp, fp, _, _) = score_escalation(&escalated_rows, threshold);
        if ratio(tp, tp + fp) >= baseline_yes_precision {
            selected = threshold;
            break;
        }
    }

    let mut cascade: BTreeMap<&str, Counts> = BTreeMap::new();
    for (i, (check, predicted, _)) in rows.iter().enumerate() {
        let decision = match predicted {
            Some(p) => Some(*p),
            None => match escalated[i] {
                Some((EntailmentLabel::Entailment, p_e)) if p_e >= selected => Some(true),
                Some((EntailmentLabel::Contradiction, _)) => Some(false),
                _ => None,
            },
        };
        cascade
            .entry(check.partition)
            .or_default()
            .add(decision, check.truth);
    }

    let mut escalated_by_partition: BTreeMap<&str, Counts> = BTreeMap::new();
    for (partition, truth, label, p_e, _) in &escalated_rows {
        let decision = match label {
            EntailmentLabel::Entailment if *p_e >= selected => Some(true),
            EntailmentLabel::Contradiction => Some(false),
            _ => None,
        };
        escalated_by_partition
            .entry(partition)
            .or_default()
            .add(decision, *truth);
    }

    let payload = json!({
        "runner": "v4_noul",
        "engine": alr_semantic::SEMANTIC_ENGINE_VERSION,
        "dataset": "data/kit_jev_100.json",
        "nli_model": nli.model_id(),
        "nli_manifest_sha256": manifest.compute_sha256(),
        "checks": checks.len(),
        "partitions": PARTITIONS.iter().map(|p| (p.to_string(), json!(checks.iter().filter(|c| c.partition == *p).count()))).collect::<serde_json::Map<String, Value>>(),
        "baseline_lexical": PARTITIONS.iter().map(|p| (p.to_string(), baseline.get(p).cloned().unwrap_or_default().to_json())).collect::<serde_json::Map<String, Value>>(),
        "escalated_subset": escalated_by_partition.iter().map(|(p, c)| (p.to_string(), c.to_json())).collect::<serde_json::Map<String, Value>>(),
        "cascade_with_nli": PARTITIONS.iter().map(|p| (p.to_string(), cascade.get(p).cloned().unwrap_or_default().to_json())).collect::<serde_json::Map<String, Value>>(),
        "threshold_grid_dev": grid,
        "threshold_selected": selected,
        "escalated_cases": escalated_rows.len(),
    });
    if let Some(parent) = std::path::Path::new(&out).parent() {
        std::fs::create_dir_all(parent).ok();
    }
    std::fs::write(&out, serde_json::to_string_pretty(&payload)?)?;
    println!("threshold selected on dev: {selected}");
    println!("wrote {out}");
    Ok(())
}

fn score_escalation(
    rows: &[(&'static str, bool, EntailmentLabel, f64, f64)],
    threshold: f64,
) -> (usize, usize, usize, usize) {
    let mut tp = 0;
    let mut fp = 0;
    let mut tn = 0;
    let mut fn_ = 0;
    for (_, truth, label, p_e, _) in rows {
        let decision = match label {
            EntailmentLabel::Entailment if *p_e >= threshold => Some(true),
            EntailmentLabel::Contradiction => Some(false),
            _ => None,
        };
        match (decision, truth) {
            (Some(true), true) => tp += 1,
            (Some(true), false) => fp += 1,
            (Some(false), false) => tn += 1,
            (Some(false), true) => fn_ += 1,
            _ => {}
        }
    }
    (tp, fp, tn, fn_)
}

/// Strip the question frame so the instruction can serve as a hypothesis.
fn core(instruction: &str) -> String {
    let mut text = instruction.trim().trim_end_matches('?').to_string();
    for prefix in [
        "O que a pessoa pediu ",
        "O que o cliente pediu ",
        "O que o usuário pediu ",
        "o que a pessoa pediu ",
    ] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = rest.to_string();
            break;
        }
    }
    if let Some(idx) = text.find("(ex.") {
        text.truncate(idx);
    }
    text.trim().to_string()
}

fn collect(catalog: &KitCatalog) -> Vec<Check> {
    let mut out = Vec::new();
    for app in catalog.apps.iter().filter(|a| a.modelo) {
        let partition = partition_of(&app.id).as_str();
        // The sealed partition is reserved for one final, frozen evaluation. Running it here
        // would spend it on development-time comparison, so it is excluded by construction.
        if partition == "sealed_final" {
            continue;
        }
        for case in &app.casos {
            for (qid, question) in &case.request.questions {
                if question.r#type != "noul" {
                    continue;
                }
                let Some(expected) = case.esperado.get(qid) else {
                    continue;
                };
                let truth = match expected {
                    Value::Bool(b) => *b,
                    Value::Number(n) => n.as_i64().map(|v| v != 0).unwrap_or(false),
                    _ => continue,
                };
                out.push(Check {
                    partition,
                    state: case.request.state.as_text(),
                    query: semantic_query_text(&case.request.state.to_json()),
                    instructions: question.instructions.clone().unwrap_or_default(),
                    truth,
                });
            }
        }
    }
    out
}

fn arg_value(flag: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}
