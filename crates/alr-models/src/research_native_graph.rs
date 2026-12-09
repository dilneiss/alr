//! Portable CPU replay of the corrected QA-SRL/UD contextual encoder.
//! Weights are explicitly pinned by SHA-256. This is an interpretation
//! proposal component, not a semantic decision authority.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const MAX_BYTES: usize = 128 * 1024 * 1024;
const D: usize = 64;
const H: usize = 128;
const MAX_TOKENS: usize = 64;
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tensor {
    pub(crate) shape: Vec<usize>,
    pub(crate) values: Vec<f32>,
}
impl Tensor {
    pub(crate) fn check(&self, shape: &[usize]) -> Result<()> {
        ensure!(
            self.shape == shape
                && shape.iter().product::<usize>() == self.values.len()
                && self.values.iter().all(|x| x.is_finite()),
            "invalid tensor"
        );
        Ok(())
    }
    pub(crate) fn row(&self, i: usize, n: usize) -> &[f32] {
        &self.values[i * n..(i + 1) * n]
    }
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeGraph {
    schema: String,
    vocabulary: BTreeMap<String, usize>,
    tensors: BTreeMap<String, Tensor>,
    #[serde(skip)]
    pub(crate) artifact_sha256: String,
}
#[derive(Debug, Serialize)]
pub struct GraphEdge {
    pub predicate: usize,
    pub start: usize,
    pub end: usize,
    pub role: usize,
    pub score: f32,
}
#[derive(Debug, Serialize)]
pub struct GraphEncoding {
    pub tokens: Vec<String>,
    pub contextual: Vec<Vec<f32>>,
    pub edges: Vec<GraphEdge>,
}
pub(crate) fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}
fn gelu(x: f32) -> f32 {
    // Abramowitz-Stegun erf approximation (max absolute error ~1.5e-7).
    let z = x * std::f32::consts::FRAC_1_SQRT_2;
    let t = 1.0 / (1.0 + 0.3275911 * z.abs());
    let y = 1.0
        - ((((1.0614054 * t - 1.4531521) * t + 1.4214138) * t - 0.28449672) * t + 0.2548296)
            * t
            * (-z * z).exp();
    x * 0.5 * (1.0 + y.copysign(z))
}
pub(crate) fn softmax(v: &mut [f32]) {
    let max = v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0;
    for x in v.iter_mut() {
        *x = (*x - max).exp();
        sum += *x;
    }
    for x in v {
        *x /= sum;
    }
}
// Exact BLAKE2s with 4-byte output and a single final block, used ONLY
// for the legacy character-feature buckets. Integrity uses SHA-256.
fn gram_hash(bytes: &[u8]) -> u32 {
    debug_assert!(bytes.len() <= 64);
    const IV: [u32; 8] = [
        0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A, 0x510E527F, 0x9B05688C, 0x1F83D9AB,
        0x5BE0CD19,
    ];
    const SIG: [[usize; 16]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
        [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
        [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
        [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
        [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
        [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
        [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
        [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
        [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    ];
    fn mix(v: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, x: u32, y: u32) {
        v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
        v[d] = (v[d] ^ v[a]).rotate_right(16);
        v[c] = v[c].wrapping_add(v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(12);
        v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
        v[d] = (v[d] ^ v[a]).rotate_right(8);
        v[c] = v[c].wrapping_add(v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(7);
    }
    let mut buf = [0u8; 64];
    buf[..bytes.len()].copy_from_slice(bytes);
    let mut m = [0u32; 16];
    for (i, ch) in buf.as_chunks::<4>().0.iter().enumerate() {
        m[i] = u32::from_le_bytes(*ch);
    }
    let mut h = IV;
    h[0] ^= 0x01010004;
    let mut v = [0u32; 16];
    v[..8].copy_from_slice(&h);
    v[8..].copy_from_slice(&IV);
    v[12] ^= bytes.len() as u32;
    v[14] = !v[14];
    for s in SIG {
        for (i, (a, b, c, d)) in [
            (0, 4, 8, 12),
            (1, 5, 9, 13),
            (2, 6, 10, 14),
            (3, 7, 11, 15),
            (0, 5, 10, 15),
            (1, 6, 11, 12),
            (2, 7, 8, 13),
            (3, 4, 9, 14),
        ]
        .into_iter()
        .enumerate()
        {
            mix(&mut v, a, b, c, d, m[s[2 * i]], m[s[2 * i + 1]]);
        }
    }
    h[0] ^ v[0] ^ v[8]
}
fn grams(word: &str) -> Vec<usize> {
    let chars: Vec<_> = format!("<{}>", word.to_lowercase()).chars().collect();
    let mut result = Vec::new();
    for n in [2, 3] {
        for w in chars.windows(n) {
            let text: String = w.iter().collect();
            result.push(1 + (gram_hash(text.as_bytes()) % 4095) as usize);
            if result.len() == 20 {
                return result;
            }
        }
    }
    result
}
impl NativeGraph {
    pub fn load(bytes: &[u8], expected: &str) -> Result<Self> {
        ensure!(
            bytes.len() <= MAX_BYTES && hex::encode(Sha256::digest(bytes)) == expected,
            "graph identity mismatch"
        );
        let mut graph: Self = serde_json::from_slice(bytes)?;
        graph.artifact_sha256 = expected.to_owned();
        ensure!(
            graph.schema == "ALR-NATIVE-GRAPH-1" && graph.vocabulary.len() <= 200_000,
            "graph schema"
        );
        let n = graph.vocabulary.len() + 3;
        ensure!(
            graph.vocabulary.values().all(|&i| i >= 3 && i < n),
            "invalid vocabulary"
        );
        let mut required = vec![
            ("parser.word.weight".to_owned(), vec![n, 48]),
            ("parser.char.weight".into(), vec![4096, 32]),
            ("parser.language.weight".into(), vec![2, 8]),
            ("parser.arc".into(), vec![64, 64]),
            ("length.weight".into(), vec![25, 8]),
            ("role".into(), vec![7, 64]),
        ];
        for (name, o, i) in [
            ("parser.dep.0", 64, 128),
            ("parser.gov.0", 64, 128),
            ("parser.root_bias", 1, 64),
            ("pred", 1, 128),
            ("p", 64, 128),
            ("span.0", 96, 392),
            ("span.2", 64, 96),
            ("rolebias", 7, 128),
            ("count", 17, 128),
        ] {
            required.push((format!("{name}.weight"), vec![o, i]));
            required.push((format!("{name}.bias"), vec![o]));
        }
        for layer in 0..2 {
            for rev in ["", "_reverse"] {
                let input = if layer == 0 { 88 } else { 128 };
                for (k, shape) in [
                    ("weight_ih", vec![192, input]),
                    ("weight_hh", vec![192, 64]),
                    ("bias_ih", vec![192]),
                    ("bias_hh", vec![192]),
                ] {
                    required.push((format!("parser.context.{k}_l{layer}{rev}"), shape));
                }
            }
        }
        ensure!(graph.tensors.len() == required.len(), "unexpected tensors");
        for (key, shape) in required {
            graph
                .tensors
                .get(&key)
                .context("missing graph tensor")?
                .check(&shape)?;
        }
        Ok(graph)
    }
    fn t(&self, key: &str) -> &Tensor {
        &self.tensors[key]
    }
    fn linear(&self, name: &str, x: &[f32]) -> Vec<f32> {
        let w = self.t(&format!("{name}.weight"));
        let b = self.t(&format!("{name}.bias"));
        (0..b.values.len())
            .map(|i| dot(w.row(i, x.len()), x) + b.values[i])
            .collect()
    }
    fn gru(&self, seq: &[Vec<f32>], layer: usize, reverse: bool) -> Vec<Vec<f32>> {
        let suffix = format!("_l{layer}{}", if reverse { "_reverse" } else { "" });
        let wi = self.t(&format!("parser.context.weight_ih{suffix}"));
        let wh = self.t(&format!("parser.context.weight_hh{suffix}"));
        let bi = self.t(&format!("parser.context.bias_ih{suffix}"));
        let bh = self.t(&format!("parser.context.bias_hh{suffix}"));
        let mut state = vec![0.; D];
        let mut out = vec![vec![0.; D]; seq.len()];
        for j in 0..seq.len() {
            let i = if reverse { seq.len() - 1 - j } else { j };
            let x = &seq[i];
            let next: Vec<_> = (0..D)
                .map(|k| {
                    let input = |g| dot(wi.row(g * D + k, x.len()), x) + bi.values[g * D + k];
                    let hidden = |g| dot(wh.row(g * D + k, D), &state) + bh.values[g * D + k];
                    let r = sigmoid(input(0) + hidden(0));
                    let z = sigmoid(input(1) + hidden(1));
                    let n = (input(2) + r * hidden(2)).tanh();
                    (1. - z) * n + z * state[k]
                })
                .collect();
            state = next;
            out[i].clone_from(&state);
        }
        out
    }
    pub fn encode_tokens(&self, tokens: &[String], language: usize) -> Result<Vec<Vec<f32>>> {
        ensure!(
            (1..=MAX_TOKENS).contains(&tokens.len())
                && language < 2
                && tokens.iter().all(|s| s.len() <= 1024),
            "graph token budget"
        );
        let mut seq = Vec::new();
        for token in std::iter::once(None).chain(tokens.iter().map(Some)) {
            let index = token.map_or(2, |s| {
                self.vocabulary.get(&s.to_lowercase()).copied().unwrap_or(1)
            });
            let mut x = self.t("parser.word.weight").row(index, 48).to_vec();
            let mut ch = [0.; 32];
            if let Some(word) = token {
                let ids = grams(word);
                for i in &ids {
                    for (a, b) in ch.iter_mut().zip(self.t("parser.char.weight").row(*i, 32)) {
                        *a += *b;
                    }
                }
                for a in &mut ch {
                    *a /= ids.len().max(1) as f32;
                }
            }
            x.extend(ch);
            x.extend(self.t("parser.language.weight").row(language, 8));
            seq.push(x);
        }
        for layer in 0..2 {
            let a = self.gru(&seq, layer, false);
            let b = self.gru(&seq, layer, true);
            seq = a
                .into_iter()
                .zip(b)
                .map(|(mut x, y)| {
                    x.extend(y);
                    x
                })
                .collect();
        }
        let dep: Vec<Vec<f32>> = seq
            .iter()
            .map(|x| {
                self.linear("parser.dep.0", x)
                    .into_iter()
                    .map(gelu)
                    .collect()
            })
            .collect();
        let gov: Vec<Vec<f32>> = seq
            .iter()
            .map(|x| {
                self.linear("parser.gov.0", x)
                    .into_iter()
                    .map(gelu)
                    .collect()
            })
            .collect();
        let bias: Vec<_> = gov
            .iter()
            .map(|x| self.linear("parser.root_bias", x)[0])
            .collect();
        let arc = self.t("parser.arc");
        let mut result = Vec::new();
        for i in 1..seq.len() {
            let mut d = [0.; 64];
            for (j, x) in dep[i].iter().enumerate() {
                for (a, b) in d.iter_mut().zip(arc.row(j, 64)) {
                    *a += x * b;
                }
            }
            let mut scores: Vec<_> = gov
                .iter()
                .zip(&bias)
                .enumerate()
                .map(|(j, (g, b))| if i == j { -1e4 } else { dot(&d, g) + b })
                .collect();
            softmax(&mut scores);
            let mut h = seq[i].clone();
            for (s, v) in scores.iter().zip(&seq) {
                for (a, b) in h.iter_mut().zip(v) {
                    *a += 0.5 * s * b;
                }
            }
            result.push(h);
        }
        ensure!(
            result.iter().flatten().all(|v| v.is_finite()),
            "nonfinite encoding"
        );
        Ok(result)
    }
    pub fn analyze_tokens(&self, tokens: &[String], language: usize) -> Result<GraphEncoding> {
        let h = self.encode_tokens(tokens, language)?;
        let mut spans = Vec::new();
        for a in 0..h.len() {
            let mut sum = [0.; H];
            for b in a + 1..=h.len().min(a + 24) {
                for (v, x) in sum.iter_mut().zip(&h[b - 1]) {
                    *v += x;
                }
                let mut x = h[a].clone();
                x.extend(&h[b - 1]);
                x.extend(sum.iter().map(|v| v / (b - a) as f32));
                x.extend(self.t("length.weight").row(b - a, 8));
                let s: Vec<_> = self.linear("span.0", &x).into_iter().map(gelu).collect();
                spans.push((a, b, self.linear("span.2", &s)));
            }
        }
        let mut edges = Vec::new();
        for (p, v) in h.iter().enumerate() {
            if self.linear("pred", v)[0] <= 0. {
                continue;
            }
            let pv = self.linear("p", v);
            let rb = self.linear("rolebias", v);
            let count = self
                .linear("count", v)
                .into_iter()
                .enumerate()
                .max_by(|(i, a), (j, b)| a.total_cmp(b).then_with(|| j.cmp(i)))
                .context("count")?
                .0;
            let mut candidates = Vec::new();
            for (a, b, s) in &spans {
                if *a <= p && p < *b {
                    continue;
                }
                let z: Vec<_> = s.iter().zip(&pv).map(|(x, y)| (x + y).tanh()).collect();
                for (r, base) in rb.iter().enumerate() {
                    candidates.push(GraphEdge {
                        predicate: p,
                        start: *a,
                        end: *b,
                        role: r,
                        score: dot(&z, self.t("role").row(r, 64)) + base,
                    });
                }
            }
            candidates.sort_by(|a, b| {
                b.score
                    .total_cmp(&a.score)
                    .then_with(|| (a.start, a.end, a.role).cmp(&(b.start, b.end, b.role)))
            });
            edges.extend(candidates.into_iter().take(count));
        }
        Ok(GraphEncoding {
            tokens: tokens.to_vec(),
            contextual: h,
            edges,
        })
    }
    /// Overlapping contextual windows are representation units only, never
    /// independent assertions. Every edge retains its original token indices.
    pub(crate) fn analyze_document(
        &self,
        tokens: &[String],
        segments: &[(usize, usize)],
        language: usize,
    ) -> Result<GraphEncoding> {
        ensure!((1..=256).contains(&tokens.len()), "document graph budget");
        let mut contextual = vec![vec![0.; H]; tokens.len()];
        let mut weights = vec![0.; tokens.len()];
        let mut edges = BTreeMap::new();
        let mut cursor = 0;
        for &(start, end) in segments {
            ensure!(
                start == cursor && start < end && end <= tokens.len(),
                "document segment coverage"
            );
            let mut left = start;
            loop {
                let right = (left + 64).min(end);
                let graph = self.analyze_tokens(&tokens[left..right], language)?;
                for (i, row) in graph.contextual.iter().enumerate() {
                    let w = (i + 1).min(right - left - i).min(16) as f32;
                    for (a, b) in contextual[left + i].iter_mut().zip(row) {
                        *a += w * b;
                    }
                    weights[left + i] += w;
                }
                for mut e in graph.edges {
                    e.predicate += left;
                    e.start += left;
                    e.end += left;
                    let key = (e.predicate, e.start, e.end, e.role);
                    let previous = edges.entry(key).or_insert_with(|| GraphEdge {
                        predicate: e.predicate,
                        start: e.start,
                        end: e.end,
                        role: e.role,
                        score: e.score,
                    });
                    if e.score > previous.score {
                        previous.score = e.score;
                    }
                }
                if right == end {
                    break;
                }
                left += 32;
            }
            cursor = end;
        }
        ensure!(
            cursor == tokens.len() && weights.iter().all(|v| *v > 0.),
            "incomplete document graph"
        );
        for (row, w) in contextual.iter_mut().zip(weights) {
            for x in row {
                *x /= w;
            }
        }
        Ok(GraphEncoding {
            tokens: tokens.to_vec(),
            contextual,
            edges: edges.into_values().collect(),
        })
    }
}
