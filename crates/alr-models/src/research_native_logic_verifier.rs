//! Evidence-conditioned verification of a complete source-bound formula.
//! Trained on FOLIO human logical forms and witnessed non-equivalent
//! alternatives. The score ranks hypotheses only; it cannot certify truth.
use crate::research_native_graph::{dot, softmax, Tensor};
use crate::research_native_logic::{LogicProposal, V};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const D: usize = 64;
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeLogicVerifier {
    schema: String,
    logic_sha256: String,
    tensors: BTreeMap<String, Tensor>,
}
pub(crate) struct FormulaContext {
    text: Vec<Vec<f32>>,
    spans: Vec<Vec<f32>>,
}
fn cat(xs: &[&[f32]]) -> Vec<f32> {
    xs.iter().flat_map(|x| x.iter().copied()).collect()
}
fn mean(xs: &[Vec<f32>]) -> Vec<f32> {
    let mut out = vec![0.; D];
    for x in xs {
        for (a, b) in out.iter_mut().zip(x) {
            *a += b;
        }
    }
    for a in &mut out {
        *a /= xs.len().max(1) as f32;
    }
    out
}
fn arity(op: &str) -> usize {
    match op {
        "all" | "some" | "not" => 1,
        "and" | "or" | "xor" | "imp" | "iff" | "a1" => 2,
        "a2" => 3,
        "a3" => 4,
        _ => 0,
    }
}
impl NativeLogicVerifier {
    pub fn load(bytes: &[u8], expected: &str, logic_sha: &str) -> Result<Self> {
        ensure!(
            bytes.len() <= 16 * 1024 * 1024 && hex::encode(Sha256::digest(bytes)) == expected,
            "logic verifier identity mismatch"
        );
        let v: Self = serde_json::from_slice(bytes)?;
        ensure!(
            v.schema == "ALR-NATIVE-LOGIC-VERIFIER-1" && v.logic_sha256 == logic_sha,
            "logic verifier requires original compiler"
        );
        let layers = [
            ("text", 64, 142),
            ("span", 64, 392),
            ("leaf", 64, 128),
            ("node", 64, 320),
            ("program_q", 32, 64),
            ("text_k", 32, 64),
            ("text_val", 64, 64),
            ("program_val", 64, 64),
            ("align", 64, 256),
            ("head1", 64, 192),
            ("head2", 1, 64),
        ];
        ensure!(
            v.tensors.len() == layers.len() * 2 + 1,
            "logic verifier tensor inventory"
        );
        for (n, o, i) in layers {
            v.tensors
                .get(&format!("{n}.weight"))
                .context("missing verifier weight")?
                .check(&[o, i])?;
            v.tensors
                .get(&format!("{n}.bias"))
                .context("missing verifier bias")?
                .check(&[o])?;
        }
        v.tensors
            .get("opcode.weight")
            .context("missing opcode embeddings")?
            .check(&[V.len(), 64])?;
        Ok(v)
    }
    fn t(&self, k: &str) -> &Tensor {
        &self.tensors[k]
    }
    fn linear(&self, n: &str, x: &[f32]) -> Vec<f32> {
        let w = self.t(&format!("{n}.weight"));
        let b = self.t(&format!("{n}.bias"));
        b.values
            .iter()
            .enumerate()
            .map(|(i, b)| dot(w.row(i, x.len()), x) + b)
            .collect()
    }
    fn layer(&self, n: &str, x: &[f32]) -> Vec<f32> {
        self.linear(n, x).into_iter().map(f32::tanh).collect()
    }
    pub(crate) fn prepare(
        &self,
        logic_sha: &str,
        tokens: &[Vec<f32>],
        spans: &[Vec<f32>],
    ) -> Result<FormulaContext> {
        ensure!(
            self.logic_sha256 == logic_sha,
            "wrong compiler for verifier"
        );
        ensure!(
            !tokens.is_empty()
                && tokens.len() <= 64
                && tokens.iter().all(|x| x.len() == 142)
                && !spans.is_empty()
                && spans.iter().all(|x| x.len() == 392),
            "formula feature shape"
        );
        Ok(FormulaContext {
            text: tokens.iter().map(|x| self.layer("text", x)).collect(),
            spans: spans.iter().map(|x| self.layer("span", x)).collect(),
        })
    }
    fn compose(
        &self,
        ctx: &FormulaContext,
        p: &[String],
        binding: &BTreeMap<&str, usize>,
        cursor: &mut usize,
        depth: usize,
        nodes: &mut Vec<Vec<f32>>,
    ) -> Result<Vec<f32>> {
        ensure!(depth <= 16, "formula verifier depth");
        let op = p.get(*cursor).context("incomplete formula")?.as_str();
        *cursor += 1;
        let id = V
            .iter()
            .position(|t| *t == op)
            .context("unknown formula token")?;
        ensure!(id > 2, "invalid formula token");
        let embedding = self.t("opcode.weight").row(id, D);
        let n = arity(op);
        let v = if n == 0 {
            if let Some(i) = binding.get(op) {
                let span = ctx.spans.get(*i).context("invalid bound span")?;
                self.layer("leaf", &cat(&[embedding, span]))
            } else {
                ensure!(matches!(op, "v0" | "v1" | "v2"), "unbound formula leaf");
                embedding.to_vec()
            }
        } else {
            let mut children = Vec::new();
            for _ in 0..n {
                children.push(self.compose(ctx, p, binding, cursor, depth + 1, nodes)?);
            }
            if matches!(op, "and" | "or" | "xor" | "iff") {
                let a = &children[0];
                let b = &children[1];
                let sum: Vec<_> = a.iter().zip(b).map(|(a, b)| a + b).collect();
                let diff: Vec<_> = a.iter().zip(b).map(|(a, b)| (a - b).abs()).collect();
                children = vec![sum, diff];
            }
            let mut feature = embedding.to_vec();
            for c in children {
                feature.extend(c);
            }
            feature.resize(5 * D, 0.);
            self.layer("node", &feature)
        };
        nodes.push(v.clone());
        Ok(v)
    }
    fn align(&self, a: &[Vec<f32>], b: &[Vec<f32>]) -> Vec<f32> {
        let rows: Vec<_> = a
            .iter()
            .zip(b)
            .map(|(x, y)| {
                let diff: Vec<_> = x.iter().zip(y).map(|(a, b)| a - b).collect();
                let prod: Vec<_> = x.iter().zip(y).map(|(a, b)| a * b).collect();
                self.layer("align", &cat(&[x, y, &diff, &prod]))
            })
            .collect();
        mean(&rows)
    }
    pub(crate) fn score(
        &self,
        ctx: &FormulaContext,
        proposal: &LogicProposal,
        pool: &[(usize, usize)],
    ) -> Result<f32> {
        ensure!(
            (1..=64).contains(&proposal.program.len()),
            "formula verifier program budget"
        );
        let mut binding = BTreeMap::new();
        for (key, span) in &proposal.bindings {
            let idx = pool
                .binary_search(&(span.token_range[0], span.token_range[1]))
                .map_err(|_| anyhow::anyhow!("span not in original inventory"))?;
            binding.insert(key.as_str(), idx);
        }
        let mut cursor = 0;
        let mut nodes = Vec::new();
        let root = self.compose(ctx, &proposal.program, &binding, &mut cursor, 0, &mut nodes)?;
        ensure!(cursor == proposal.program.len(), "trailing formula");
        let q: Vec<_> = nodes.iter().map(|v| self.linear("program_q", v)).collect();
        let k: Vec<_> = ctx.text.iter().map(|v| self.linear("text_k", v)).collect();
        let tv: Vec<_> = ctx
            .text
            .iter()
            .map(|v| self.linear("text_val", v))
            .collect();
        let pv: Vec<_> = nodes
            .iter()
            .map(|v| self.linear("program_val", v))
            .collect();
        let sim: Vec<Vec<f32>> = q
            .iter()
            .map(|x| k.iter().map(|y| dot(x, y) / 32f32.sqrt()).collect())
            .collect();
        let attend = |weights: Vec<f32>, values: &[Vec<f32>]| {
            let mut weights = weights;
            softmax(&mut weights);
            let mut x = vec![0.; D];
            for (v, w) in values.iter().zip(weights) {
                for (a, b) in x.iter_mut().zip(v) {
                    *a += w * b;
                }
            }
            x
        };
        let a: Vec<_> = sim.iter().map(|row| attend(row.clone(), &tv)).collect();
        let b: Vec<_> = (0..ctx.text.len())
            .map(|j| attend(sim.iter().map(|row| row[j]).collect(), &pv))
            .collect();
        let pa = self.align(&nodes, &a);
        let ta = self.align(&ctx.text, &b);
        let score = self.linear("head2", &self.layer("head1", &cat(&[&root, &pa, &ta])))[0];
        ensure!(score.is_finite(), "nonfinite formula verifier score");
        Ok(score)
    }
}
