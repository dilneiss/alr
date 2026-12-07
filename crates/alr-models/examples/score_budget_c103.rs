//! C103 research-only Score evidence selection. No serving activation.
use alr_models::{
    dynamic_score::{parse_rubric, RubricScoreOutcome},
    noul_v93::tokenize_folded_words,
    semantic_compiler::SemanticCompilerModel,
    semantic_v95::evaluate_score_v95,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const DIM: usize = 6;

#[derive(Deserialize)]
struct Group {
    id: String,
    levels: Vec<String>,
    documents: Vec<String>,
}

#[derive(Deserialize)]
struct Policy {
    weights: [f64; DIM],
    bias: f64,
    top_one: bool,
}

fn digest(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn words(text: &str) -> BTreeSet<String> {
    tokenize_folded_words(text)
        .into_iter()
        .filter(|w| w.len() >= 2)
        .collect()
}

fn pack(
    docs: &[String],
    order: &[usize],
    budget: usize,
    top_one: bool,
    count: impl Fn(&str) -> usize,
) -> (String, Vec<usize>) {
    let mut text = String::new();
    let mut selected = Vec::new();
    for &i in order {
        if docs[i].trim().is_empty() {
            continue;
        }
        let next = if text.is_empty() {
            docs[i].clone()
        } else {
            format!("{text}. {}", docs[i])
        };
        if count(&next) <= budget {
            text = next;
            selected.push(i);
            if top_one {
                break;
            }
        }
    }
    (text, selected)
}

fn outcome(out: &RubricScoreOutcome) -> Value {
    json!({"abstained":out.abstained,"level":out.level,"score":out.score,
        "confidence":out.confidence,"probabilities":out.probabilities,
        "evidence_strength":out.evidence_strength,"action_authorized":out.action_authorized})
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        args.len() == 2 || args.len() == 3,
        "artifact, inventory, optional policy"
    );
    let raw = std::fs::read(&args[0])?;
    let input = std::fs::read(&args[1])?;
    let groups: Vec<Group> = serde_json::from_slice(&input)?;
    let model = SemanticCompilerModel::from_bytes(&raw)?;
    let spec = model.spec.v95.as_ref().context("missing V95")?;
    let budget = spec.max_seq_len.saturating_sub(2);
    let policy_raw = args.get(2).map(std::fs::read).transpose()?;
    let policy: Option<Policy> = policy_raw
        .as_ref()
        .map(|r| serde_json::from_slice(r))
        .transpose()?;
    if let Some(p) = &policy {
        ensure!(
            p.bias.is_finite() && p.weights.iter().all(|w| w.is_finite()),
            "invalid policy"
        );
    }
    let count = |text: &str| spec.tokenize_raw_pieces(text).len();
    let mut ids = BTreeSet::new();
    let mut rows = Vec::new();
    for g in groups {
        ensure!(
            ids.insert(g.id.clone()) && g.documents.len() >= 2 && g.documents.len() <= 8,
            "invalid group"
        );
        let rubric = parse_rubric(&json!(g.levels))?;
        let mut df = BTreeMap::new();
        for level in &g.levels {
            for w in words(level) {
                *df.entry(w).or_insert(0usize) += 1;
            }
        }
        let mut features = Vec::new();
        let mut doc_out = Vec::new();
        for text in &g.documents {
            let tokens = words(text);
            let hits = tokens.iter().filter(|w| df.contains_key(*w)).count();
            let discriminative = tokens
                .iter()
                .filter_map(|w| df.get(w))
                .map(|&n| (g.levels.len() as f64 / n as f64).ln())
                .sum::<f64>();
            let o = evaluate_score_v95(&model, text, &rubric);
            ensure!(!o.action_authorized, "unexpected authorization");
            let f = [
                (hits as f64 / df.len().clamp(1, 8) as f64).clamp(0.05, 1.),
                discriminative / tokens.len().max(1) as f64,
                hits as f64 / tokens.len().max(1) as f64,
                o.confidence,
                o.evidence_strength,
                if o.abstained { 0. } else { 1. },
            ];
            ensure!(f.iter().all(|x| x.is_finite()), "nonfinite features");
            features.push(f);
            doc_out.push(outcome(&o));
        }
        // The baseline reproduces the lexical overlap ordering on this
        // synthetic equal-trust, no-prompt inventory, then joins all records.
        let mut order: Vec<_> = (0..g.documents.len()).collect();
        order.sort_by(|&a, &b| features[b][0].total_cmp(&features[a][0]).then(a.cmp(&b)));
        let joined = order
            .iter()
            .map(|&i| g.documents[i].as_str())
            .collect::<Vec<_>>()
            .join(". ");
        let baseline = evaluate_score_v95(&model, &joined, &rubric);
        ensure!(
            !baseline.action_authorized,
            "unexpected baseline authorization"
        );
        let joined_tokens = count(&joined);
        let mut research = Value::Null;
        if let Some(p) = &policy {
            let scores: Vec<_> = features
                .iter()
                .map(|f| p.bias + p.weights.iter().zip(f).map(|(a, b)| a * b).sum::<f64>())
                .collect();
            order.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]).then(a.cmp(&b)));
            let (text, selected) = pack(&g.documents, &order, budget, p.top_one, count);
            let tokens = count(&text);
            ensure!(tokens <= budget, "budget overflow");
            let o = if selected.is_empty() {
                Value::Null
            } else {
                let result = evaluate_score_v95(&model, &text, &rubric);
                ensure!(
                    !result.action_authorized,
                    "unexpected research authorization"
                );
                outcome(&result)
            };
            research = json!({"selected":selected,"tokens":tokens,"outcome":o,"order":order});
        }
        rows.push(json!({"id":g.id,"features":features,"documents":doc_out,
            "document_tokens":g.documents.iter().map(|t|count(t)).collect::<Vec<_>>(),
            "joined_tokens":joined_tokens,"baseline":outcome(&baseline),"research":research}));
    }
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({
            "source_snapshot":option_env!("ALR_SOURCE_SNAPSHOT"),"artifact_sha256":digest(&raw),
            "inventory_sha256":digest(&input),"policy_sha256":policy_raw.as_deref().map(digest),
            "budget":budget,"rows":rows,"research_only":true,"action_authorized":false
        }),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_records_only_and_oversized_records_skipped() {
        let docs = vec!["oversized record here".into(), "aa".into(), "bb".into()];
        let (text, selected) = pack(&docs, &[0, 1, 2], 6, false, str::len);
        assert_eq!(text, "aa. bb");
        assert_eq!(selected, vec![1, 2]);
        assert_eq!(
            pack(&docs, &[0], 6, false, str::len),
            (String::new(), vec![])
        );
    }

    #[test]
    fn separator_budget_and_top_one() {
        let docs = vec!["aa".into(), "bb".into()];
        assert_eq!(
            pack(&docs, &[0, 1], 5, false, str::len),
            ("aa".into(), vec![0])
        );
        assert_eq!(
            pack(&docs, &[1, 0], 10, true, str::len),
            ("bb".into(), vec![1])
        );
    }
}
