//! C100 research-only token interaction capture and portable linear ranker.
use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v95::{EncodedTextV95, SemanticRuntimeMemoryMode};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const DIM: usize = 12;

#[derive(Deserialize)]
struct Group {
    id: String,
    query: String,
    candidates: Vec<String>,
}

#[derive(Deserialize)]
struct Inventory {
    train_documents: Vec<String>,
    groups: Vec<Group>,
}

#[derive(Deserialize)]
struct Policy {
    weights: [f64; DIM],
    bias: f64,
    mix: f64,
}

fn digest(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}

fn dot(a: &[f32], b: &[f32]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(&x, &y)| f64::from(x) * f64::from(y))
        .sum()
}

fn standardize(values: &[f64]) -> Vec<f64> {
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    let sd = (values.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n)
        .sqrt()
        .max(1e-8);
    values.iter().map(|x| (x - mean) / sd).collect()
}

fn interaction(
    q: &EncodedTextV95,
    c: &EncodedTextV95,
    qi: &[u32],
    ci: &[u32],
    td: usize,
    idf: &BTreeMap<u32, f64>,
    unknown: f64,
) -> [f64; DIM] {
    // Exclude BOS/EOS from content interactions. Empty content fails closed
    // to zero features, rather than matching on the special boundary tokens.
    let nq = qi.len().saturating_sub(2);
    let nc = ci.len().saturating_sub(2);
    if nq == 0 || nc == 0 {
        return [0.; DIM];
    }
    let qtokens = &qi[1..qi.len() - 1];
    let ctokens = &ci[1..ci.len() - 1];
    let weight = |id: &u32| idf.get(id).copied().unwrap_or(unknown);
    let qw: Vec<_> = qtokens.iter().map(weight).collect();
    let cw: Vec<_> = ctokens.iter().map(weight).collect();
    let mut qmax = vec![f64::NEG_INFINITY; nq];
    let mut cmax = vec![f64::NEG_INFINITY; nc];
    let mut qsecond = vec![f64::NEG_INFINITY; nq];
    let mut qbest = vec![0; nq];
    let mut cbest = vec![0; nc];
    for i in 0..nq {
        let a = &q.tok_vecs[(i + 1) * td..(i + 2) * td];
        for j in 0..nc {
            let b = &c.tok_vecs[(j + 1) * td..(j + 2) * td];
            let s = dot(a, b).clamp(-1., 1.);
            if s > qmax[i] {
                qsecond[i] = qmax[i];
                qmax[i] = s;
                qbest[i] = j;
            } else if s > qsecond[i] {
                qsecond[i] = s;
            }
            if s > cmax[j] {
                cmax[j] = s;
                cbest[j] = i;
            }
        }
    }
    let avg = |x: &[f64], w: &[f64]| {
        x.iter().zip(w).map(|(a, b)| a * b).sum::<f64>() / w.iter().sum::<f64>()
    };
    let qmean = avg(&qmax, &qw);
    let cmean = avg(&cmax, &cw);
    let reciprocal: Vec<_> = qbest
        .iter()
        .enumerate()
        .map(|(i, &j)| if cbest[j] == i { qmax[i].max(0.) } else { 0. })
        .collect();
    let margins: Vec<_> = qmax
        .iter()
        .zip(&qsecond)
        .map(|(a, b)| if b.is_finite() { (a - b).max(0.) } else { 0. })
        .collect();
    let exactq: Vec<_> = qtokens
        .iter()
        .map(|id| if ctokens.contains(id) { 1. } else { 0. })
        .collect();
    let exactc: Vec<_> = ctokens
        .iter()
        .map(|id| if qtokens.contains(id) { 1. } else { 0. })
        .collect();
    let coverage = |x: &[f64], w: &[f64]| {
        let matched: Vec<_> = x.iter().map(|s| if *s >= 0.7 { 1. } else { 0. }).collect();
        avg(&matched, w)
    };
    [
        qmax.iter().sum::<f64>() / nq as f64,
        cmax.iter().sum::<f64>() / nc as f64,
        qmean,
        cmean,
        avg(&reciprocal, &qw),
        avg(&margins, &qw),
        coverage(&qmax, &qw),
        coverage(&cmax, &cw),
        avg(&exactq, &qw),
        avg(&exactc, &cw),
        qmax.iter().copied().fold(1., f64::min),
        dot(&q.sent_vec, &c.sent_vec).clamp(-1., 1.),
    ]
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        args.len() == 2 || args.len() == 3,
        "artifact, inventory and optional policy required"
    );
    let raw = std::fs::read(&args[0])?;
    let input = std::fs::read(&args[1])?;
    let inventory: Inventory = serde_json::from_slice(&input)?;
    ensure!(
        !inventory.train_documents.is_empty() && !inventory.groups.is_empty(),
        "empty inventory"
    );
    let model = SemanticCompilerModel::from_bytes(&raw)?;
    let v = model.spec.v95.as_ref().context("missing V95")?;
    ensure!(
        v.set_runtime_memory_mode(SemanticRuntimeMemoryMode::F32Dequantized),
        "mode rejected"
    );
    let policy_raw = args.get(2).map(std::fs::read).transpose()?;
    let policy: Option<Policy> = policy_raw
        .as_ref()
        .map(|r| serde_json::from_slice(r))
        .transpose()?;
    if let Some(p) = &policy {
        ensure!(
            p.weights.iter().all(|x| x.is_finite())
                && p.bias.is_finite()
                && (0. ..=1.).contains(&p.mix),
            "invalid policy"
        );
    }
    let mut df = BTreeMap::new();
    for text in &inventory.train_documents {
        for id in v
            .tokenize_wrapped(text)
            .into_iter()
            .filter(|id| *id != 0 && *id != 2)
            .collect::<BTreeSet<_>>()
        {
            *df.entry(id).or_insert(0usize) += 1;
        }
    }
    let n = inventory.train_documents.len() as f64;
    let idf: BTreeMap<_, _> = df
        .into_iter()
        .map(|(id, count)| (id, 1. + ((n + 1.) / (count as f64 + 1.)).ln()))
        .collect();
    let unknown = 1. + (n + 1.).ln();
    let mut encoded = HashMap::new();
    let mut ids = BTreeSet::new();
    let mut rows = Vec::new();
    for g in inventory.groups {
        ensure!(
            ids.insert(g.id.clone()) && g.candidates.len() >= 2,
            "invalid group"
        );
        let candidates: Vec<_> = g
            .candidates
            .iter()
            .enumerate()
            .map(|(i, t)| (format!("{i:08}"), t.clone()))
            .collect();
        let out = model.decide(&g.query, &candidates);
        ensure!(
            out.ranking.len() == candidates.len(),
            "incomplete runtime ranking"
        );
        for text in std::iter::once(&g.query).chain(g.candidates.iter()) {
            if !encoded.contains_key(text) {
                let tokens = v.tokenize_wrapped(text);
                let e = v.encode_text(&model, text);
                ensure!(
                    tokens.len() == e.token_count && e.tok_vecs.len() == tokens.len() * v.tok_dim,
                    "invalid token alignment"
                );
                encoded.insert(text.clone(), (tokens, e));
            }
        }
        let (qi, q) = &encoded[&g.query];
        let mut features = Vec::new();
        let mut scores = vec![0.; candidates.len()];
        for rank in &out.ranking {
            let i: usize = rank.label.parse()?;
            ensure!(
                i < scores.len() && rank.raw_logit.is_finite(),
                "invalid rank"
            );
            scores[i] = rank.raw_logit;
        }
        for text in &g.candidates {
            let (ci, c) = &encoded[text];
            let f = interaction(q, c, qi, ci, v.tok_dim, &idf, unknown);
            ensure!(f.iter().all(|x| x.is_finite()), "nonfinite features");
            features.push(f);
        }
        let rank: Vec<usize> = out
            .ranking
            .iter()
            .map(|r| r.label.parse())
            .collect::<std::result::Result<_, _>>()?;
        let winner = if let Some(p) = &policy {
            let head: Vec<_> = features
                .iter()
                .map(|f| p.bias + p.weights.iter().zip(f).map(|(a, b)| a * b).sum::<f64>())
                .collect();
            let a = standardize(&scores);
            let b = standardize(&head);
            (0..scores.len())
                .max_by(|&i, &j| {
                    ((1. - p.mix) * a[i] + p.mix * b[i])
                        .total_cmp(&((1. - p.mix) * a[j] + p.mix * b[j]))
                        .then_with(|| j.cmp(&i))
                })
                .context("empty score")?
        } else {
            rank[0]
        };
        rows.push(
            json!({"id":g.id,"features":features,"runtime_scores":scores,"runtime_rank":rank,
            "runtime_accepted":!out.abstained,"research_winner":winner}),
        );
    }
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({
            "source_snapshot":option_env!("ALR_SOURCE_SNAPSHOT"),"artifact_sha256":digest(&raw),
            "inventory_sha256":digest(&input),"policy_sha256":policy_raw.as_deref().map(digest),
            "idf_documents":n,"idf_vocabulary":idf.len(),"rows":rows
        }),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_standardization_is_finite() {
        assert_eq!(standardize(&[2., 2.]), vec![0., 0.]);
    }

    #[test]
    fn special_tokens_do_not_create_content_match() {
        let empty = EncodedTextV95 {
            token_count: 2,
            sent_vec: [0.; 384],
            choice_sent_vec: None,
            tok_vecs: vec![1., 1.],
            xa_vecs: vec![],
            noul_xa_vecs: vec![],
            factual_xa_vecs: vec![],
        };
        assert_eq!(
            interaction(&empty, &empty, &[0, 2], &[0, 2], 1, &BTreeMap::new(), 1.),
            [0.; DIM]
        );
    }
}
