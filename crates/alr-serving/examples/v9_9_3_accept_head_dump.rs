//! V9.9.3 developer utility: dump the runtime's own 12-dimension V9.6 acceptance
//! feature vector, per item, for the partitions a head may be fitted and selected on.
//!
//! The features are captured by `alr_models::semantic_v95` from the *same* code path
//! that makes the production decision, so a fitted head sees exactly what the runtime
//! sees. Nothing here changes the runtime's decision: it only records it.

#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v95::{
    set_capture_v96_accept_features, take_v96_accept_features, V96_NUM_ACCEPT_FEATURES,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use v9_data::{
    collect_calibration_eval_views, collect_dev_eval_views, read_json, read_jsonl, DescPair,
    IdCase, IntentRow, NamedCand, NaturalSplits,
};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

struct Dumper<'a> {
    out: BufWriter<File>,
    rows: usize,
    captures: usize,
    model: &'a SemanticCompilerModel,
}

impl Dumper<'_> {
    fn emit(&mut self, split: &str, group: &str, row: serde_json::Value) {
        let _ = writeln!(self.out, "{row}");
        self.rows += 1;
        let _ = (split, group);
    }

    fn decide_row(
        &mut self,
        split: &str,
        group: &str,
        id: &str,
        text: &str,
        cands: &[NamedCand],
        gold: Option<&str>,
    ) {
        let outcome = self.model.decide(text, cands);
        let features = take_v96_accept_features();
        if features.is_some() {
            self.captures += 1;
        }
        let top1 = outcome
            .ranking
            .first()
            .map(|r| r.label.clone())
            .unwrap_or_default();
        let choice = outcome.choice.clone().unwrap_or_default();
        let row = json!({
            "split": split,
            "group": group,
            "id": id,
            "k": cands.len(),
            "gold": gold,
            "top1": top1,
            "choice": choice,
            "top1_correct": gold.is_some_and(|g| g == top1),
            "choice_correct": gold.is_some_and(|g| g == choice),
            "accepted": !outcome.abstained,
            "abstained": outcome.abstained,
            "confidence": outcome.confidence,
            "reason": outcome.reason,
            "applicability_prob": outcome
                .decision_evidence
                .as_ref()
                .and_then(|ev| ev.applicability_prob),
            "features": features.map(|f| f.to_vec()),
        });
        self.emit(split, group, row);
    }
}

fn id_cases(
    rows: &[IntentRow],
    cands: &[NamedCand],
    absent_every: usize,
) -> (Vec<IdCase>, Vec<(String, Vec<NamedCand>)>) {
    let mut present = Vec::new();
    let mut absent = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        present.push((r.text.clone(), cands.to_vec(), r.label.clone()));
        if absent_every > 0 && i % absent_every == 0 {
            let without_gold: Vec<NamedCand> = cands
                .iter()
                .filter(|(l, _)| l != &r.label)
                .cloned()
                .collect();
            absent.push((r.text.clone(), without_gold));
        }
    }
    (present, absent)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let model_path = arg(&args, "--model").expect("--model <candidate.alrsr1> is required");
    let out_path = arg(&args, "--out").expect("--out <features.jsonl> is required");
    let limit: usize = arg(&args, "--limit")
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);
    let requested: Vec<String> = arg(&args, "--splits")
        .map(|v| v.split(',').map(str::trim).map(str::to_string).collect())
        .unwrap_or_default();
    let wanted = |name: &str| requested.is_empty() || requested.iter().any(|s| s == name);

    let raw = std::fs::read(&model_path).expect("read candidate");
    let model = SemanticCompilerModel::from_bytes(&raw).expect("decode candidate");
    set_capture_v96_accept_features(true);

    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");

    let out = File::create(&out_path).expect("create output");
    let mut d = Dumper {
        out: BufWriter::new(out),
        rows: 0,
        captures: 0,
        model: &model,
    };

    // Fit partitions: banking77 train intents (47) and the disjoint calibration intents (15).
    if wanted("bank_train") {
        let cands: Vec<NamedCand> = splits
            .banking77
            .train_intents
            .iter()
            .map(|l| (l.clone(), bank_descs[l].primary.clone()))
            .collect();
        let rows: Vec<IntentRow> =
            read_jsonl::<IntentRow>("data/datasets/dev_export/banking77/train.jsonl")
                .into_iter()
                .filter(|r| {
                    !r.is_oos && splits.banking77.train_intents.iter().any(|l| l == &r.label)
                })
                .take(limit)
                .collect();
        let (present, absent) = id_cases(&rows, &cands, 3);
        for (text, c, gold) in present.iter() {
            d.decide_row("bank_train", "present", "", text, c, Some(gold));
        }
        for (text, c) in absent.iter() {
            d.decide_row("bank_train", "absent", "", text, c, None);
        }
    }

    let cal_views = collect_calibration_eval_views(&splits, &bank_descs, &clinc_descs);
    if wanted("bank_cal") {
        if let Some((ids, miss)) = cal_views.get("banking77_cal") {
            for (i, (text, c, gold)) in ids.iter().take(limit).enumerate() {
                d.decide_row(
                    "bank_cal",
                    "present",
                    &format!("bcal_{i:05}"),
                    text,
                    c,
                    Some(gold),
                );
            }
            for (i, (text, c)) in miss.iter().take(limit).enumerate() {
                d.decide_row(
                    "bank_cal",
                    "absent",
                    &format!("bcal_m_{i:05}"),
                    text,
                    c,
                    None,
                );
            }
        }
    }
    if wanted("clinc_cal") {
        if let Some((ids, oos)) = cal_views.get("clinc150_cal") {
            for (i, (text, c, gold)) in ids.iter().take(limit).enumerate() {
                d.decide_row(
                    "clinc_cal",
                    "present",
                    &format!("ccal_{i:05}"),
                    text,
                    c,
                    Some(gold),
                );
            }
            for (i, (text, c)) in oos.iter().take(limit).enumerate() {
                d.decide_row(
                    "clinc_cal",
                    "absent",
                    &format!("ccal_m_{i:05}"),
                    text,
                    c,
                    None,
                );
            }
        }
    }

    // Evaluation partitions: recorded so the fit can be *reported* honestly without
    // ever being used to choose a weight or a threshold.
    let (dev_views, _, _) = collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);
    for name in ["banking77", "clinc150", "clinc150_paraphrase"] {
        if !wanted(name) {
            continue;
        }
        if let Some((ids, miss)) = dev_views.get(name) {
            let split = if name == "banking77" {
                "eval_bank"
            } else {
                "eval_clinc"
            };
            for (i, (text, c, gold)) in ids.iter().take(limit).enumerate() {
                d.decide_row(
                    split,
                    "present",
                    &format!("{name}_{i:05}"),
                    text,
                    c,
                    Some(gold),
                );
            }
            for (i, (text, c)) in miss.iter().take(limit).enumerate() {
                d.decide_row(split, "absent", &format!("{name}_m_{i:05}"), text, c, None);
            }
        }
    }
    if wanted("clinc150_natural_oos") {
        if let Some((_, miss)) = dev_views.get("clinc150_natural_oos") {
            for (i, (text, c)) in miss.iter().take(limit).enumerate() {
                d.decide_row(
                    "eval_natural_oos",
                    "absent",
                    &format!("oosp_{i:05}"),
                    text,
                    c,
                    None,
                );
            }
        }
    }

    d.out.flush().expect("flush");
    println!(
        "wrote {out_path}: {} rows, {} with captured features ({} dims)",
        d.rows, d.captures, V96_NUM_ACCEPT_FEATURES
    );
    assert_eq!(
        d.captures, d.rows,
        "every row must carry the runtime's own features"
    );
}
