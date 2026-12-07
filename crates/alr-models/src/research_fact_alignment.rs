//! Development-only contrastive supervision for masked fact extraction.
//! Scores are experimental logits, not calibrated probabilities or authority.
use crate::semantic_compiler::SemanticCompilerModel;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const DIM: usize = 16;
const STEPS: usize = 400;
const STEP_SIZE: f64 = 0.05;
const L2: f64 = 0.02;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContrastExample {
    pub prototype: String,
    pub context: String,
    pub aligned: bool,
    pub factual: bool,
}

#[derive(Clone, Copy, Serialize)]
pub struct AlignmentScores {
    pub alignment_logit: f64,
    pub factuality_logit: f64,
}

impl AlignmentScores {
    pub fn accepts(self) -> bool {
        self.accepts_mode(GuardMode::Both)
    }

    pub fn accepts_mode(self, mode: GuardMode) -> bool {
        self.alignment_logit.is_finite()
            && self.factuality_logit.is_finite()
            && match mode {
                GuardMode::Both => self.alignment_logit >= 0.0 && self.factuality_logit >= 0.0,
                GuardMode::Alignment => self.alignment_logit >= 0.0,
                GuardMode::Factuality => self.factuality_logit >= 0.0,
            }
    }
}

#[derive(Clone, Copy)]
pub enum GuardMode {
    Both,
    Alignment,
    Factuality,
}

pub(crate) struct Head {
    weights: Vec<f64>,
    bias: f64,
    mean: Vec<f64>,
    scale: Vec<f64>,
}

impl Head {
    pub(crate) fn fit(rows: &[Vec<f64>], labels: &[bool]) -> Result<Self> {
        ensure!(
            !rows.is_empty() && rows.len() == labels.len(),
            "invalid contrast supervision"
        );
        let n = rows.len() as f64;
        let dim = rows[0].len();
        ensure!(
            dim > 0
                && rows
                    .iter()
                    .all(|r| r.len() == dim && r.iter().all(|x| x.is_finite())),
            "invalid contrast features"
        );
        let positives = labels.iter().filter(|x| **x).count() as f64;
        ensure!(
            positives > 0.0 && positives < n,
            "both contrast classes required"
        );
        let mean: Vec<_> = (0..dim)
            .map(|i| rows.iter().map(|r| r[i]).sum::<f64>() / n)
            .collect();
        let scale: Vec<_> = (0..dim)
            .map(|i| {
                (rows.iter().map(|r| (r[i] - mean[i]).powi(2)).sum::<f64>() / n)
                    .sqrt()
                    .max(0.1)
            })
            .collect();
        let standardized: Vec<Vec<_>> = rows
            .iter()
            .map(|r| (0..dim).map(|i| (r[i] - mean[i]) / scale[i]).collect())
            .collect();
        let mut weights = vec![0.0; dim];
        let mut bias = 0.0;
        for _ in 0..STEPS {
            let mut gradient = vec![0.0; dim];
            let mut db = 0.0;
            for (x, &label) in standardized.iter().zip(labels) {
                let z = bias + weights.iter().zip(x).map(|(w, v)| w * v).sum::<f64>();
                let probability = 1.0 / (1.0 + (-z.clamp(-40.0, 40.0)).exp());
                let class_weight = if label {
                    0.5 / positives
                } else {
                    0.5 / (n - positives)
                };
                let err = (probability - f64::from(u8::from(label))) * class_weight;
                db += err;
                for (g, v) in gradient.iter_mut().zip(x) {
                    *g += err * v;
                }
            }
            for (w, g) in weights.iter_mut().zip(gradient) {
                *w -= STEP_SIZE * (g + L2 * *w);
            }
            bias -= STEP_SIZE * db;
        }
        Ok(Self {
            weights,
            bias,
            mean,
            scale,
        })
    }

    pub(crate) fn score(&self, x: &[f64]) -> f64 {
        self.bias
            + self
                .weights
                .iter()
                .zip(x.iter().zip(self.mean.iter().zip(&self.scale)))
                .map(|(w, (v, (m, s)))| w * (v - m) / s)
                .sum::<f64>()
    }
}

fn words(text: &str) -> Vec<String> {
    crate::intent_representation::fold_text(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn features(
    model: &SemanticCompilerModel,
    prototype: &str,
    context: &str,
) -> Result<[f64; DIM]> {
    let spec = model
        .spec
        .v95
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("semantic representation required"))?;
    let ext = spec
        .v96
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("centered representation required"))?;
    let budget = spec.max_seq_len.saturating_sub(2);
    ensure!(
        prototype.len() <= 512
            && context.len() <= 512
            && spec.tokenize_raw_pieces(prototype).len() <= budget
            && spec.tokenize_raw_pieces(context).len() <= budget,
        "contrast context exceeds budget"
    );
    let p = spec.encode_text_cached(model, prototype);
    let c = spec.encode_text_cached(model, context);
    let (a, b) = spec.maxsim_pair(&p, &c);
    let forward = spec.factual_relation_probs(&c, &p);
    let reverse = spec.factual_relation_probs(&p, &c);
    let pw = words(prototype);
    let cw = words(context);
    let ps: BTreeSet<_> = pw.iter().collect();
    let cs: BTreeSet<_> = cw.iter().collect();
    let shared = ps.intersection(&cs).count() as f64;
    let pn = ps.len().max(1) as f64;
    let cn = cs.len().max(1) as f64;
    let structural = crate::noul_v93::split_clauses(context);
    let factual = structural.len() == 1 && structural[0].is_factual;
    let out = [
        ext.centered_cosine(&p.sent_vec, &c.sent_vec),
        a,
        b,
        forward[0],
        forward[1],
        forward[2],
        reverse[0],
        reverse[1],
        reverse[2],
        shared / pn,
        shared / cn,
        shared / (pn + cn - shared).max(1.0),
        (cn - pn) / pn,
        (cn - pn).abs() / pn,
        f64::from(u8::from(factual)),
        f64::from(u8::from(structural.len() > 1)),
    ];
    ensure!(
        out.iter().all(|v| v.is_finite()),
        "nonfinite contrast features"
    );
    Ok(out)
}

fn factual_features(base: [f64; DIM], context: &str, vocab: &BTreeMap<String, usize>) -> Vec<f64> {
    let mut out = base.to_vec();
    out.resize(DIM + vocab.len(), 0.0);
    for word in words(context) {
        if let Some(i) = vocab.get(&word) {
            out[DIM + i] = 1.0;
        }
    }
    out
}

pub struct AlignmentGuard {
    aligned: Head,
    factual: Head,
    vocab: BTreeMap<String, usize>,
}

impl AlignmentGuard {
    pub fn learn(model: &SemanticCompilerModel, examples: &[ContrastExample]) -> Result<Self> {
        ensure!(
            (4..=4096).contains(&examples.len()),
            "invalid contrast inventory"
        );
        let mut pairs = BTreeSet::new();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for e in examples {
            ensure!(
                pairs.insert((&e.prototype, &e.context)),
                "duplicate contrast example"
            );
            for w in words(&e.context).into_iter().collect::<BTreeSet<_>>() {
                *counts.entry(w).or_default() += 1;
            }
        }
        let vocab = counts
            .into_iter()
            .filter(|(_, n)| *n >= 2)
            .take(1024)
            .enumerate()
            .map(|(i, (w, _))| (w, i))
            .collect();
        let mut x = Vec::new();
        let mut z = Vec::new();
        let mut y = Vec::new();
        let mut f = Vec::new();
        for e in examples {
            let base = features(model, &e.prototype, &e.context)?;
            x.push(base.to_vec());
            z.push(factual_features(base, &e.context, &vocab));
            y.push(e.aligned);
            f.push(e.factual);
        }
        Ok(Self {
            aligned: Head::fit(&x, &y)?,
            factual: Head::fit(&z, &f)?,
            vocab,
        })
    }

    pub fn score(
        &self,
        model: &SemanticCompilerModel,
        prototype: &str,
        context: &str,
    ) -> Result<AlignmentScores> {
        let base = features(model, prototype, context)?;
        Ok(AlignmentScores {
            alignment_logit: self.aligned.score(&base),
            factuality_logit: self
                .factual
                .score(&factual_features(base, context, &self.vocab)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ablation_modes_are_independent_and_fail_closed() {
        let s = AlignmentScores {
            alignment_logit: -1.0,
            factuality_logit: 1.0,
        };
        assert!(!s.accepts());
        assert!(!s.accepts_mode(GuardMode::Alignment));
        assert!(s.accepts_mode(GuardMode::Factuality));
        let s = AlignmentScores {
            alignment_logit: 1.0,
            factuality_logit: -1.0,
        };
        assert!(s.accepts_mode(GuardMode::Alignment));
        assert!(!s.accepts_mode(GuardMode::Factuality));
        assert!(!AlignmentScores {
            alignment_logit: f64::NAN,
            factuality_logit: 1.0
        }
        .accepts_mode(GuardMode::Factuality));
    }
    #[test]
    fn balanced_head_learns_separable_examples() {
        let h = Head::fit(
            &[vec![-2.], vec![-1.], vec![1.], vec![2.]],
            &[false, false, true, true],
        )
        .unwrap();
        assert!(h.score(&[-1.5]) < 0.0 && h.score(&[1.5]) > 0.0);
        assert!(Head::fit(&[vec![1.]], &[true]).is_err());
    }
}
