//! V9.9.3 workstream B developer utility: dump the *actual retrieved candidate pool*
//! of every episode the runtime decides, with the full per-candidate ranking
//! components (bi-encoder cosine, MaxSim, Cross-Attention logit, pair-applicability,
//! NLI, structural guard) plus the label the runtime put first.
//!
//! This is the input for an offline study of the ranking policy: because the runtime
//! only sends the top `rerank_top_k` fast-score candidates to Cross-Attention, a
//! stronger candidate-conditioned reranker cannot be evaluated from the acceptance
//! features alone. The capture below records the Cross-Attention logit of *every*
//! candidate (diagnostics only) while leaving the production decision untouched.
//!
//! No gold candidate is ever injected: every pool is the one the runtime used,
//! including the label-removed (absent) pools.

#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::semantic_compiler::{SemanticChoiceOutcome, SemanticCompilerModel};
use alr_models::semantic_v95::{
    set_capture_v96_accept_features, take_v96_accept_features, take_v96_candidates,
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

struct Dumper {
    out: BufWriter<File>,
    rows: usize,
    candidates: usize,
}

impl Dumper {
    fn emit(
        &mut self,
        partition: (&str, &str),
        id: &str,
        text: &str,
        cands: &[NamedCand],
        gold: Option<&str>,
        outcome: &SemanticChoiceOutcome,
    ) {
        let (split, group) = partition;
        let expected_k = cands.len();
        let feats = take_v96_accept_features();
        assert!(
            feats.is_some(),
            "acceptance features missing for {split}/{id}: capture is off"
        );
        let captured = take_v96_candidates().expect("per-candidate capture missing");
        assert_eq!(
            captured.len(),
            expected_k,
            "captured {} candidates for {split}/{id}, pool has {expected_k}",
            captured.len()
        );
        let top1 = outcome
            .ranking
            .first()
            .map(|r| r.label.clone())
            .unwrap_or_default();
        let choice = outcome.choice.clone().unwrap_or_default();
        let cand_rows: Vec<serde_json::Value> = captured
            .iter()
            .map(|c| {
                json!({
                    "label": c.label,
                    "fast": c.fast_score,
                    "cc": c.cos_centered,
                    "cos384": c.cos384,
                    "mq": c.ms_q2c,
                    "mc": c.ms_c2q,
                    "cross": c.cross_logit,
                    "pair": c.pair_app_logit,
                    "ent": c.nli_ent,
                    "con": c.nli_con,
                    "cmdneg": c.cmd_neg_conflict,
                    "final": c.final_logit,
                    "reranked": c.reranked,
                })
            })
            .collect();
        let row = json!({
            "split": split,
            "group": group,
            "id": id,
            "text_sha256": sha256_hex(text),
            "k": cands.len(),
            "gold": gold,
            "top1": top1,
            "choice": choice,
            "accepted": !outcome.abstained,
            "reason": outcome.reason,
            "top1_correct": gold.is_some_and(|g| g == top1),
            "candidates": cand_rows,
        });
        let _ = writeln!(self.out, "{row}");
        self.rows += 1;
        self.candidates += expected_k;
    }
}

fn sha256_hex(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    let d = h.finalize();
    let mut out = String::with_capacity(64);
    for b in d {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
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
    let out_path = arg(&args, "--out").expect("--out <shortlists.jsonl> is required");
    let limit: usize = arg(&args, "--limit")
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);
    let requested: Vec<String> = arg(&args, "--splits")
        .map(|v| v.split(',').map(str::trim).map(str::to_string).collect())
        .unwrap_or_default();
    let wanted = |name: &str| requested.is_empty() || requested.iter().any(|s| s == name);

    let raw = std::fs::read(&model_path).expect("read candidate");
    let model = SemanticCompilerModel::from_bytes(&raw).expect("decode candidate");
    // Record every scoring component, including K values the choice path uses below.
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
        candidates: 0,
    };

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
        let (present, absent) = id_cases(&rows, &cands, 5);
        for (i, (text, c, gold)) in present.iter().enumerate() {
            let o = model.decide(text, c);
            d.emit(
                ("bank_train", "present"),
                &format!("btr_{i:05}"),
                text,
                c,
                Some(gold),
                &o,
            );
        }
        for (i, (text, c)) in absent.iter().enumerate() {
            let o = model.decide(text, c);
            d.emit(
                ("bank_train", "absent"),
                &format!("btr_m_{i:05}"),
                text,
                c,
                None,
                &o,
            );
        }
    }

    let cal_views = collect_calibration_eval_views(&splits, &bank_descs, &clinc_descs);
    for (view, split, group_prefix) in [
        ("banking77_cal", "bank_cal", "bcal"),
        ("clinc150_cal", "clinc_cal", "ccal"),
    ] {
        if !wanted(split) {
            continue;
        }
        let Some((ids, miss)) = cal_views.get(view) else {
            continue;
        };
        for (i, (text, c, gold)) in ids.iter().take(limit).enumerate() {
            let o = model.decide(text, c);
            d.emit(
                (split, "present"),
                &format!("{group_prefix}_{i:05}"),
                text,
                c,
                Some(gold),
                &o,
            );
        }
        for (i, (text, c)) in miss.iter().take(limit).enumerate() {
            let o = model.decide(text, c);
            d.emit(
                (split, "absent"),
                &format!("{group_prefix}_m_{i:05}"),
                text,
                c,
                None,
                &o,
            );
        }
    }

    let (dev_views, _, _) = collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);
    for (view, split, group_prefix) in [
        ("banking77", "eval_bank", "b"),
        ("banking77_paraphrase", "eval_bank_paraphrase", "bp"),
        ("clinc150", "eval_clinc", "c"),
        ("clinc150_paraphrase", "eval_clinc_paraphrase", "cp"),
    ] {
        if !wanted(split) {
            continue;
        }
        if let Some((ids, miss)) = dev_views.get(view) {
            for (i, (text, c, gold)) in ids.iter().take(limit).enumerate() {
                let o = model.decide(text, c);
                d.emit(
                    (split, "present"),
                    &format!("{group_prefix}_{i:05}"),
                    text,
                    c,
                    Some(gold),
                    &o,
                );
            }
            for (i, (text, c)) in miss.iter().take(limit).enumerate() {
                let o = model.decide(text, c);
                d.emit(
                    (split, "absent"),
                    &format!("{group_prefix}_m_{i:05}"),
                    text,
                    c,
                    None,
                    &o,
                );
            }
        }
    }
    if wanted("eval_natural_oos") {
        if let Some((_, miss)) = dev_views.get("clinc150_natural_oos") {
            for (i, (text, c)) in miss.iter().take(limit).enumerate() {
                let o = model.decide(text, c);
                d.emit(
                    ("eval_natural_oos", "absent"),
                    &format!("oosp_{i:05}"),
                    text,
                    c,
                    None,
                    &o,
                );
            }
        }
    }

    d.out.flush().expect("flush");
    println!(
        "wrote {out_path}: {} episodes, {} candidate scores",
        d.rows, d.candidates
    );
}
