//! Joint learned proposal and full-program ranking, entirely local Rust.
//! Neither model likelihood nor exact execution certifies natural-language truth.
use crate::research_native_graph::{dot, softmax, NativeGraph, Tensor};
use crate::research_numeric_program::{
    execute_numeric, source_numeric_feature, Instruction, NumericProgram, NumericRecord,
    NumericReplay, Operand, Operation, SourceOperandTrace,
};
use crate::research_proposition_program::source_token_ranges;
use crate::research_table_cells::{TableBinding, TableRecordLayout, ValidatedTables};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(crate) const OPS: [&str; 5] = ["add", "subtract", "multiply", "divide", "greater"];
pub(crate) const CONSTANTS: [i64; 16] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, -1, 100, 1000, 100000, 1000000,
];
const WIDTH: usize = 12;
const D: usize = 64;
const PAIR_RANK: usize = 16;
const MAX_NUMBERS: usize = 96;
type DecoderStart = (Vec<f32>, Vec<f32>, Vec<Vec<f32>>);
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeProgramModel {
    schema: String,
    graph_sha256: String,
    tensors: BTreeMap<String, Tensor>,
    #[serde(skip)]
    template_planner: Option<crate::research_native_numeric_template::NativeNumericTemplate>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProgramFeatures {
    pub q: Vec<f32>,
    pub n: Vec<Vec<f32>>,
}
#[derive(Debug, Clone, Serialize)]
pub struct ProgramCandidate {
    pub score: f32,
    pub likelihood: f32,
    pub program: Vec<Instruction>,
}
#[derive(Debug, Serialize)]
pub struct ExecutedCandidate {
    pub proposal: ProgramCandidate,
    pub replay: NumericReplay,
}
#[derive(Debug, Clone)]
pub(crate) struct Mention {
    pub(crate) record: usize,
    pub(crate) start: usize,
    pub(crate) end: usize,
    value: f64,
    aliases: Vec<SourceOperandTrace>,
    pub(crate) table: Option<TableBinding>,
}
impl Mention {
    pub(crate) fn matches_source(&self, record: usize, start: usize, end: usize) -> bool {
        self.record == record && self.start == start && self.end == end
            || self
                .aliases
                .iter()
                .any(|a| a.record == record && a.start == start && a.end == end)
    }
}

/// Explicit research ablations. Frozen weights do not become qualified for
/// a different representation merely because the feature dimensions match.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TableFeatureMode {
    Aliases,
    Axes,
}
#[derive(Clone)]
struct Beam {
    likelihood: f32,
    state: Vec<f32>,
    memory: Vec<Vec<f32>>,
    steps: Vec<(usize, usize, usize)>,
}
#[derive(Clone)]
struct Finished {
    score: f32,
    likelihood: f32,
    steps: Vec<(usize, usize, usize)>,
}
fn digest(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
fn mean(xs: &[Vec<f32>], dim: usize) -> Vec<f32> {
    let mut y = vec![0.; dim];
    for x in xs {
        for (a, b) in y.iter_mut().zip(x) {
            *a += b;
        }
    }
    for a in &mut y {
        *a /= xs.len().max(1) as f32;
    }
    y
}
fn cat(xs: &[&[f32]]) -> Vec<f32> {
    xs.iter().flat_map(|s| s.iter().copied()).collect()
}
fn norm(x: &[f32]) -> f32 {
    dot(x, x).sqrt().max(1e-12)
}
fn logs(mut xs: Vec<f32>) -> Vec<f32> {
    let max = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let z = xs.iter().map(|x| (*x - max).exp()).sum::<f32>().ln() + max;
    for x in &mut xs {
        *x -= z;
    }
    xs
}
fn top(xs: &[f32], k: usize) -> Vec<usize> {
    let mut ids: Vec<_> = (0..xs.len()).collect();
    let order = |a: &usize, b: &usize| xs[*b].total_cmp(&xs[*a]).then_with(|| a.cmp(b));
    if k < ids.len() {
        ids.select_nth_unstable_by(k, order);
        ids.truncate(k);
    }
    ids.sort_by(order);
    ids
}

fn tokens(s: &str) -> Vec<String> {
    source_token_ranges(s)
        .iter()
        .map(|r| s[r[0]..r[1]].to_owned())
        .collect()
}
fn scan_mentions(
    records: &[NumericRecord],
    mut visit: impl FnMut(Mention) -> Result<()>,
) -> Result<()> {
    for (record, r) in records.iter().enumerate() {
        let b = r.text.as_bytes();
        let mut i = 0;
        while i < b.len() {
            let start = i;
            if matches!(b[i], b'+' | b'-') && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
            if !b[i].is_ascii_digit() {
                i = start + 1;
                continue;
            }
            while b.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
            while b.get(i) == Some(&b',') && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
                i += 1;
                while b.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
            }
            if b.get(i) == Some(&b'.') && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
                i += 1;
                while b.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
            }
            if b.get(i) == Some(&b'%') {
                i += 1;
            }
            if let Ok(value) = source_numeric_feature(r, start, i) {
                visit(Mention {
                    record,
                    start,
                    end: i,
                    value,
                    aliases: Vec::new(),
                    table: None,
                })?;
            }
        }
    }
    Ok(())
}
fn mentions(records: &[NumericRecord]) -> Result<Vec<Mention>> {
    let mut out = Vec::new();
    scan_mentions(records, |m| {
        out.push(m);
        ensure!(out.len() <= MAX_NUMBERS, "numeric mention budget");
        Ok(())
    })?;
    ensure!(!out.is_empty(), "no numeric evidence");
    Ok(out)
}

fn table_mentions(
    records: &[NumericRecord],
    tables: &ValidatedTables,
    mode: TableFeatureMode,
    enforce_budget: bool,
) -> Result<(Vec<Mention>, usize)> {
    let mut canonical = BTreeMap::<SourceOperandTrace, Mention>::new();
    let mut raw = 0;
    scan_mentions(records, |m| {
        raw += 1;
        let source = SourceOperandTrace {
            record: m.record,
            start: m.start,
            end: m.end,
        };
        let binding = tables.bind(m.record, m.start, m.end)?;
        let key = binding.as_ref().map_or_else(
            || source.clone(),
            |b| SourceOperandTrace {
                record: b.canonical_record,
                start: b.canonical_start,
                end: b.canonical_end,
            },
        );
        if let Some(existing) = canonical.get_mut(&key) {
            existing.aliases.push(source);
        } else {
            let table = if mode == TableFeatureMode::Axes {
                tables.bind(key.record, key.start, key.end)?
            } else {
                None
            };
            let value = source_numeric_feature(&records[key.record], key.start, key.end)?;
            canonical.insert(
                key.clone(),
                Mention {
                    record: key.record,
                    start: key.start,
                    end: key.end,
                    value,
                    aliases: vec![source],
                    table,
                },
            );
            // Diagnostic inventories may exceed the inference limit, but are
            // still bounded independently of any model or caller setting.
            ensure!(canonical.len() <= 8192, "diagnostic mention budget");
            if enforce_budget {
                ensure!(canonical.len() <= MAX_NUMBERS, "numeric mention budget");
            }
        }
        Ok(())
    })?;
    ensure!(!canonical.is_empty(), "no numeric evidence");
    let mut mentions: Vec<_> = canonical.into_values().collect();
    for m in &mut mentions {
        m.aliases.sort();
        m.aliases.dedup();
    }
    Ok((mentions, raw))
}

/// Inspect source identity and representation coverage without running a
/// learned model. A structurally valid caller layout is not a semantic proof.
pub fn table_inventory(
    records: &[NumericRecord],
    layouts: &[TableRecordLayout],
) -> Result<serde_json::Value> {
    let tables = ValidatedTables::new(records, layouts)?;
    let (mentions, raw) = table_mentions(records, &tables, TableFeatureMode::Axes, false)?;
    let rows: Vec<_> = mentions.iter().map(|m| {
        let table = m.table.as_ref().map(|b| serde_json::json!({
            "table_id":b.table_id,"row":b.row,"column":b.column,
            "row_label":b.row_label,"column_label":b.column_label,
            "cell_prefix":b.cell_prefix,"cell_suffix":b.cell_suffix,
        }));
        serde_json::json!({"record":m.record,"start":m.start,"end":m.end,"aliases":m.aliases,"table":table})
    }).collect();
    Ok(
        serde_json::json!({"schema":"ALR-NUMERIC-TABLE-REPRESENTATION-1",
        "raw_mentions":raw,"canonical_mentions":mentions.len(),"numeric_budget":MAX_NUMBERS,
        "within_budget":mentions.len()<=MAX_NUMBERS,"mentions":rows}),
    )
}
fn feature_row(
    q: &[Vec<f32>],
    qs: &[String],
    ctx: &[Vec<f32>],
    ts: &[String],
    center: usize,
    metadata: &[f32; 6],
) -> Vec<f32> {
    let qn: Vec<_> = q.iter().map(|x| norm(x)).collect();
    let cn: Vec<_> = ctx.iter().map(|x| norm(x)).collect();
    let mut sim = vec![vec![0.; ctx.len()]; q.len()];
    for (i, x) in q.iter().enumerate() {
        for (j, y) in ctx.iter().enumerate() {
            let same = qs[i].to_lowercase() == ts[j].to_lowercase()
                && qs[i].chars().all(char::is_alphanumeric);
            sim[i][j] = 3. * dot(x, y) / (qn[i] * cn[j]) + if same { 2. } else { 0. };
        }
    }
    let mut a = vec![0.; 128];
    let mut b = vec![0.; 128];
    for row in &sim {
        let mut w = row.clone();
        softmax(&mut w);
        for (y, s) in ctx.iter().zip(w) {
            for (v, t) in a.iter_mut().zip(y) {
                *v += s * t / q.len() as f32;
            }
        }
    }
    for j in 0..ctx.len() {
        let mut w: Vec<_> = sim.iter().map(|row| row[j]).collect();
        softmax(&mut w);
        for (x, s) in q.iter().zip(w) {
            for (v, t) in b.iter_mut().zip(x) {
                *v += s * t / ctx.len() as f32;
            }
        }
    }
    cat(&[&ctx[center], &mean(ctx, 128), &a, &b, metadata])
}
impl NativeProgramModel {
    pub fn with_template_planner(
        mut self,
        planner: crate::research_native_numeric_template::NativeNumericTemplate,
    ) -> Result<Self> {
        ensure!(
            planner.matches(&self.graph_sha256),
            "numeric template graph mismatch"
        );
        self.template_planner = Some(planner);
        Ok(self)
    }
    pub fn load(bytes: &[u8], expected: &str, graph_sha: &str) -> Result<Self> {
        ensure!(
            bytes.len() <= 16 * 1024 * 1024 && hex::encode(Sha256::digest(bytes)) == expected,
            "verifier identity mismatch"
        );
        let m: Self = serde_json::from_slice(bytes)?;
        ensure!(
            matches!(
                m.schema.as_str(),
                "ALR-NATIVE-PROGRAM-1"
                    | "ALR-NATIVE-PROGRAM-2"
                    | "ALR-NATIVE-PROGRAM-3"
                    | "ALR-NATIVE-PROGRAM-4"
            ) && m.graph_sha256 == graph_sha,
            "verifier graph identity mismatch"
        );
        let layers = [
            ("q", 64, 128),
            ("num", 64, 582),
            ("attention", 1, 64),
            ("init", 64, 128),
            ("operation", 6, 64),
            ("left", 64, 80),
            ("right", 64, 144),
            ("compose", 64, 272),
            ("update", 64, 128),
            ("local", 1, 64),
            ("final", 1, 192),
        ];
        ensure!(
            m.tensors.len()
                == 2 * layers.len()
                    + 2
                    + usize::from(m.schema != "ALR-NATIVE-PROGRAM-1")
                    + usize::from(matches!(
                        m.schema.as_str(),
                        "ALR-NATIVE-PROGRAM-3" | "ALR-NATIVE-PROGRAM-4"
                    ))
                    + if m.schema == "ALR-NATIVE-PROGRAM-4" {
                        16
                    } else {
                        0
                    },
            "unexpected verifier tensors"
        );
        for (name, o, i) in layers {
            m.tensors
                .get(&format!("{name}.weight"))
                .context("missing weight")?
                .check(&[o, i])?;
            m.tensors
                .get(&format!("{name}.bias"))
                .context("missing bias")?
                .check(&[o])?;
        }
        m.tensors
            .get("constants.weight")
            .context("missing constants")?
            .check(&[16, 64])?;
        m.tensors
            .get("ops.weight")
            .context("missing operations")?
            .check(&[5, 16])?;
        if m.schema != "ALR-NATIVE-PROGRAM-1" {
            m.tensors
                .get("rank_log_scale")
                .context("missing ranking scale")?
                .check(&[])?;
        }
        if matches!(
            m.schema.as_str(),
            "ALR-NATIVE-PROGRAM-3" | "ALR-NATIVE-PROGRAM-4"
        ) {
            m.tensors
                .get("evidence_log_scale")
                .context("missing evidence scale")?
                .check(&[])?;
        }
        if m.schema == "ALR-NATIVE-PROGRAM-4" {
            for (name, o, i) in [
                ("pair_l", 16, 64),
                ("pair_r", 16, 64),
                ("pair_gate", 16, 80),
                ("pair_right", 64, 80),
                ("pair_context", 64, 64),
                ("pair_query", 16, 64),
                ("pair_key", 16, 64),
                ("pair_value", 64, 64),
            ] {
                m.tensors
                    .get(&format!("{name}.weight"))
                    .context("missing pair weight")?
                    .check(&[o, i])?;
                m.tensors
                    .get(&format!("{name}.bias"))
                    .context("missing pair bias")?
                    .check(&[o])?;
            }
        }
        Ok(m)
    }
    fn t(&self, n: &str) -> &Tensor {
        &self.tensors[n]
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
    fn pointer_logits(&self, candidates: &[&Vec<f32>], query: &[f32]) -> Vec<f32> {
        let scale = if self.schema == "ALR-NATIVE-PROGRAM-3" {
            self.t("evidence_log_scale").values[0].clamp(-4., 2.).exp()
        } else {
            0.
        };
        candidates
            .iter()
            .map(|x| {
                dot(x, query) / 8.
                    + if scale != 0. {
                        scale * self.linear("attention", x)[0]
                    } else {
                        0.
                    }
            })
            .collect()
    }
    fn begin(&self, f: &ProgramFeatures) -> Result<DecoderStart> {
        ensure!(
            f.q.len() == 128
                && (1..=96).contains(&f.n.len())
                && f.n.iter().all(|n| n.len() == 518)
                && f.q
                    .iter()
                    .chain(f.n.iter().flatten())
                    .all(|v| v.is_finite()),
            "feature shape"
        );
        let q = self.layer("q", &f.q);
        let mut n: Vec<_> =
            f.n.iter()
                .map(|n| self.layer("num", &cat(&[n, &q])))
                .collect();
        if self.schema == "ALR-NATIVE-PROGRAM-4" {
            let keys: Vec<_> = n.iter().map(|x| self.linear("pair_key", x)).collect();
            let values: Vec<_> = n.iter().map(|x| self.linear("pair_value", x)).collect();
            n = n
                .iter()
                .map(|x| {
                    let query = self.linear("pair_query", x);
                    let mut scores: Vec<_> = keys.iter().map(|k| dot(k, &query) / 4.).collect();
                    softmax(&mut scores);
                    let mut context = vec![0.; D];
                    for (v, w) in values.iter().zip(scores) {
                        for (a, b) in context.iter_mut().zip(v) {
                            *a += w * b;
                        }
                    }
                    x.iter()
                        .zip(self.linear("pair_context", &context))
                        .map(|(a, b)| (a + b).tanh())
                        .collect()
                })
                .collect();
        }
        let mut a: Vec<_> = n.iter().map(|x| self.linear("attention", x)[0]).collect();
        softmax(&mut a);
        let mut v = vec![0.; D];
        for (x, w) in n.iter().zip(a) {
            for (z, t) in v.iter_mut().zip(x) {
                *z += w * t;
            }
        }
        let state = self.layer("init", &cat(&[&q, &v]));
        for i in 0..CONSTANTS.len() {
            n.push(self.t("constants.weight").row(i, D).to_vec());
        }
        Ok((q, state, n))
    }
    fn step(
        &self,
        q: &[f32],
        state: &[f32],
        op: usize,
        a: &[f32],
        b: &[f32],
    ) -> (Vec<f32>, Vec<f32>) {
        let mut x = a.to_vec();
        let mut y = b.to_vec();
        if op == 0 || op == 2 {
            for i in 0..D {
                x[i] = a[i] + b[i];
                y[i] = (a[i] - b[i]).abs();
            }
        }
        let prod: Vec<_> = a.iter().zip(b).map(|(x, y)| x * y).collect();
        let v = self.layer(
            "compose",
            &cat(&[q, &x, &y, &prod, self.t("ops.weight").row(op, 16)]),
        );
        let state = self.layer("update", &cat(&[state, &v]));
        (state, v)
    }
    fn complete(&self, q: &[f32], state: &[f32], mem: &[Vec<f32>]) -> f32 {
        self.linear("final", &cat(&[q, state, &mem[mem.len() - 1]]))[0]
            + mem.iter().map(|x| self.linear("local", x)[0]).sum::<f32>() / mem.len() as f32
    }
    fn rank_score(&self, semantic: f32, likelihood: f32, len: usize) -> f32 {
        if self.schema != "ALR-NATIVE-PROGRAM-1" {
            semantic
                + self.t("rank_log_scale").values[0].clamp(-4., 2.).exp() * likelihood
                    / (if self.schema == "ALR-NATIVE-PROGRAM-4" {
                        len + 1
                    } else {
                        3 * len + 1
                    }) as f32
        } else {
            semantic
        }
    }
    fn pair_index(op: usize, a: usize, b: usize, m: usize) -> usize {
        let (a, b) = if matches!(op, 0 | 2) && a > b {
            (b, a)
        } else {
            (a, b)
        };
        op * m * m + a * m + b
    }
    /// One normalized distribution over operation and both arguments,
    /// including STOP. The interaction is learned and order-sensitive for
    /// noncommutative arithmetic. No independent top-k operand pruning.
    fn joint_actions(&self, state: &[f32], c: &[&Vec<f32>], allow_stop: bool) -> Vec<f32> {
        let m = c.len();
        let left: Vec<_> = c.iter().map(|x| self.linear("pair_l", x)).collect();
        let right: Vec<_> = c.iter().map(|x| self.linear("pair_r", x)).collect();
        let scale = self.t("evidence_log_scale").values[0].clamp(-4., 2.).exp();
        let prior: Vec<_> = c
            .iter()
            .map(|x| scale * self.linear("attention", x)[0])
            .collect();
        let op_scores = self.linear("operation", state);
        let mut result = vec![f32::NEG_INFINITY; OPS.len() * m * m + 1];
        for (op, op_score) in op_scores.iter().take(OPS.len()).enumerate() {
            let query = cat(&[state, self.t("ops.weight").row(op, 16)]);
            let a = self.linear("left", &query);
            let b = self.linear("pair_right", &query);
            let gate = self.layer("pair_gate", &query);
            let la: Vec<_> = c
                .iter()
                .zip(&prior)
                .map(|(x, p)| dot(x, &a) / 8. + p)
                .collect();
            let rb: Vec<_> = c
                .iter()
                .zip(&prior)
                .map(|(x, p)| dot(x, &b) / 8. + p)
                .collect();
            let gated: Vec<Vec<f32>> = left
                .iter()
                .map(|x| x.iter().zip(&gate).map(|(a, b)| a * b).collect())
                .collect();
            let score = |i: usize, j: usize| {
                op_score + la[i] + rb[j] + dot(&gated[i], &right[j]) / (PAIR_RANK as f32).sqrt()
            };
            for i in 0..m {
                for j in 0..m {
                    if matches!(op, 0 | 2) && j < i {
                        continue;
                    }
                    result[op * m * m + i * m + j] = if matches!(op, 0 | 2) {
                        (score(i, j) + score(j, i)) * 0.5
                    } else {
                        score(i, j)
                    };
                }
            }
        }
        if allow_stop {
            result[OPS.len() * m * m] = op_scores[OPS.len()];
        }
        logs(result)
    }
    fn search_joint(&self, f: &ProgramFeatures) -> Result<Vec<Finished>> {
        let (q, state, base) = self.begin(f)?;
        let mut active = vec![Beam {
            likelihood: 0.,
            state,
            memory: vec![],
            steps: vec![],
        }];
        let mut finished = Vec::new();
        for depth in 0..=6 {
            let mut next = Vec::new();
            for b in active {
                let c: Vec<_> = base.iter().chain(&b.memory).collect();
                let m = c.len();
                let z = self.joint_actions(&b.state, &c, depth > 0);
                let stop = OPS.len() * m * m;
                if depth > 0 && self.live(&b.steps, base.len(), f.n.len()) {
                    let lp = b.likelihood + z[stop];
                    finished.push(Finished {
                        score: self.rank_score(
                            self.complete(&q, &b.state, &b.memory),
                            lp,
                            b.steps.len(),
                        ),
                        likelihood: lp,
                        steps: b.steps.clone(),
                    });
                }
                if depth == 6 {
                    continue;
                }
                for index in top(&z[..stop], 48) {
                    if !z[index].is_finite() {
                        continue;
                    }
                    let op = index / (m * m);
                    let a = (index / m) % m;
                    let j = index % m;
                    let lp = b.likelihood + z[index];
                    let (state, v) = self.step(&q, &b.state, op, c[a], c[j]);
                    let mut steps = b.steps.clone();
                    steps.push((op, a, j));
                    let mut memory = b.memory.clone();
                    memory.push(v);
                    if op == 4 {
                        if self.live(&steps, base.len(), f.n.len()) {
                            finished.push(Finished {
                                score: self.rank_score(
                                    self.complete(&q, &state, &memory),
                                    lp,
                                    steps.len(),
                                ),
                                likelihood: lp,
                                steps,
                            });
                        }
                    } else {
                        next.push(Beam {
                            likelihood: lp,
                            state,
                            memory,
                            steps,
                        });
                    }
                }
            }
            next.sort_by(|a, b| b.likelihood.total_cmp(&a.likelihood));
            next.truncate(WIDTH);
            if next.is_empty() {
                break;
            }
            active = next;
        }
        finished.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| b.likelihood.total_cmp(&a.likelihood))
        });
        ensure!(
            finished
                .iter()
                .all(|x| x.score.is_finite() && x.likelihood.is_finite()),
            "nonfinite joint proposals"
        );
        Ok(finished)
    }
    fn live(&self, steps: &[(usize, usize, usize)], base: usize, n: usize) -> bool {
        if self.schema == "ALR-NATIVE-PROGRAM-1" {
            return true;
        }
        if steps.is_empty() {
            return false;
        }
        let mut used = vec![false; steps.len()];
        let mut stack = vec![steps.len() - 1];
        let mut source = false;
        while let Some(i) = stack.pop() {
            if used[i] {
                continue;
            }
            used[i] = true;
            let (_, a, b) = steps[i];
            for x in [a, b] {
                if x < n {
                    source = true;
                }
                if x >= base {
                    let j = x - base;
                    if j >= i {
                        return false;
                    }
                    stack.push(j);
                }
            }
        }
        source && used.into_iter().all(|x| x)
    }
    fn search(&self, f: &ProgramFeatures) -> Result<Vec<Finished>> {
        if self.schema == "ALR-NATIVE-PROGRAM-4" {
            return self.search_joint(f);
        }
        let (q, state, base) = self.begin(f)?;
        let mut active = vec![Beam {
            likelihood: 0.,
            state,
            memory: vec![],
            steps: vec![],
        }];
        let mut finished = Vec::new();
        for depth in 0..=6 {
            let mut next = Vec::new();
            for b in active {
                let z = logs(self.linear("operation", &b.state));
                if depth > 0 && self.live(&b.steps, base.len(), f.n.len()) {
                    finished.push(Finished {
                        score: self.rank_score(
                            self.complete(&q, &b.state, &b.memory),
                            b.likelihood + z[5],
                            b.steps.len(),
                        ),
                        likelihood: b.likelihood + z[5],
                        steps: b.steps.clone(),
                    });
                }
                if depth == 6 {
                    continue;
                }
                let c: Vec<_> = base.iter().chain(&b.memory).collect();
                for op in top(&z[..5], 3) {
                    let oe = self.t("ops.weight").row(op, 16);
                    let l = self.linear("left", &cat(&[&b.state, oe]));
                    let a = logs(self.pointer_logits(&c, &l));
                    for i in top(&a, 4) {
                        let r = self.linear("right", &cat(&[&b.state, oe, c[i]]));
                        let rs = logs(self.pointer_logits(&c, &r));
                        for j in top(&rs, 4) {
                            let lp = b.likelihood + z[op] + a[i] + rs[j];
                            let (state, v) = self.step(&q, &b.state, op, c[i], c[j]);
                            let mut steps = b.steps.clone();
                            steps.push((op, i, j));
                            let mut mem = b.memory.clone();
                            mem.push(v);
                            if op == 4 {
                                if self.live(&steps, base.len(), f.n.len()) {
                                    finished.push(Finished {
                                        score: self.rank_score(
                                            self.complete(&q, &state, &mem),
                                            lp,
                                            steps.len(),
                                        ),
                                        likelihood: lp,
                                        steps,
                                    });
                                }
                            } else {
                                next.push(Beam {
                                    likelihood: lp,
                                    state,
                                    memory: mem,
                                    steps,
                                });
                            }
                        }
                    }
                }
            }
            next.sort_by(|a, b| b.likelihood.total_cmp(&a.likelihood));
            next.truncate(WIDTH);
            if next.is_empty() {
                break;
            }
            active = next;
        }
        finished.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| b.likelihood.total_cmp(&a.likelihood))
        });
        if self.schema == "ALR-NATIVE-PROGRAM-1" {
            finished.truncate(WIDTH * 2);
        }
        ensure!(
            finished
                .iter()
                .all(|x| x.score.is_finite() && x.likelihood.is_finite()),
            "nonfinite proposals"
        );
        Ok(finished)
    }
    pub fn features(
        &self,
        graph: &NativeGraph,
        records: &[NumericRecord],
        question: &str,
    ) -> Result<ProgramFeatures> {
        Ok(self.extract(graph, records, question)?.0)
    }
    pub fn table_features(
        &self,
        graph: &NativeGraph,
        records: &[NumericRecord],
        question: &str,
        layouts: &[TableRecordLayout],
        mode: TableFeatureMode,
    ) -> Result<ProgramFeatures> {
        Ok(self
            .extract_with_tables(graph, records, question, Some((layouts, mode)))?
            .0)
    }
    fn extract(
        &self,
        graph: &NativeGraph,
        records: &[NumericRecord],
        question: &str,
    ) -> Result<(ProgramFeatures, Vec<Mention>)> {
        self.extract_with_tables(graph, records, question, None)
    }
    fn extract_with_tables(
        &self,
        graph: &NativeGraph,
        records: &[NumericRecord],
        question: &str,
        tables: Option<(&[TableRecordLayout], TableFeatureMode)>,
    ) -> Result<(ProgramFeatures, Vec<Mention>)> {
        if let Some(planner) = &self.template_planner {
            planner.require_representation(tables.map(|(_, mode)| mode))?;
        }
        ensure!(
            graph.artifact_sha256 == self.graph_sha256,
            "wrong graph artifact"
        );
        ensure!(
            !records.is_empty()
                && records.len() <= 128
                && records
                    .iter()
                    .all(|r| r.text.len() <= 16384 && digest(&r.text) == r.sha256),
            "record inventory"
        );
        let qs = tokens(question);
        ensure!((1..=64).contains(&qs.len()), "question token budget");
        // Training of the QA-SRL graph was English. Do not claim PT parity.
        let q = graph.encode_tokens(&qs, 0)?;
        let ms = if let Some((layouts, mode)) = tables {
            let tables = ValidatedTables::new(records, layouts)?;
            table_mentions(records, &tables, mode, true)?.0
        } else {
            mentions(records)?
        };
        let mut n = Vec::new();
        let mut cache = BTreeMap::new();
        for m in &ms {
            let r = &records[m.record];
            let (mut ts, suffix) = if let Some(table) = &m.table {
                // Each axis has its own bounded token allowance. Late columns
                // cannot push the row label out of the numeric context.
                let mut before: Vec<_> = tokens(&table.row_label).into_iter().take(10).collect();
                before.extend(tokens(&table.column_label).into_iter().take(10));
                let prefix = tokens(&table.cell_prefix);
                before.extend_from_slice(&prefix[prefix.len().saturating_sub(10)..]);
                (before, tokens(&table.cell_suffix))
            } else {
                let prefix = tokens(&r.text[..m.start]);
                (
                    prefix[prefix.len().saturating_sub(10)..].to_vec(),
                    tokens(&r.text[m.end..]),
                )
            };
            let center = ts.len();
            ts.push(r.text[m.start..m.end].into());
            ts.extend(suffix.into_iter().take(10));
            let ctx = if let Some(v) = cache.get(&ts) {
                v
            } else {
                cache.insert(ts.clone(), graph.encode_tokens(&ts, 0)?);
                &cache[&ts]
            };
            let meta = [
                u8::from(m.value < 0.) as f32,
                (m.value.abs().ln_1p() / 20.) as f32,
                u8::from(r.text[m.start..m.end].ends_with('%')) as f32,
                u8::from(r.id == "question") as f32,
                m.record as f32 / 128.,
                m.start as f32 / 16384.,
            ];
            n.push(feature_row(&q, &qs, ctx, &ts, center, &meta));
        }
        Ok((
            ProgramFeatures {
                q: mean(&q, 128),
                n,
            },
            ms,
        ))
    }
    pub fn propose(
        &self,
        graph: &NativeGraph,
        records: &[NumericRecord],
        question: &str,
    ) -> Result<Vec<ProgramCandidate>> {
        let (f, ms) = self.extract(graph, records, question)?;
        self.propose_extracted(&f, &ms, records, question)
    }
    pub fn propose_table(
        &self,
        graph: &NativeGraph,
        records: &[NumericRecord],
        question: &str,
        layouts: &[TableRecordLayout],
        mode: TableFeatureMode,
    ) -> Result<Vec<ProgramCandidate>> {
        let (f, ms) = self.extract_with_tables(graph, records, question, Some((layouts, mode)))?;
        self.propose_extracted(&f, &ms, records, question)
    }
    fn propose_extracted(
        &self,
        f: &ProgramFeatures,
        ms: &[Mention],
        records: &[NumericRecord],
        question: &str,
    ) -> Result<Vec<ProgramCandidate>> {
        if let Some(planner) = &self.template_planner {
            return planner.propose(f, ms, records, question);
        }
        let n = ms.len();
        let base = n + CONSTANTS.len();
        let arg = |i: usize| {
            if i < n {
                let m = &ms[i];
                Operand::Source {
                    record: m.record,
                    start: m.start,
                    end: m.end,
                }
            } else if i < base {
                Operand::Constant {
                    value: CONSTANTS[i - n],
                }
            } else {
                Operand::Step { index: i - base }
            }
        };
        let mut proposals = self
            .search(f)?
            .into_iter()
            .map(|p| {
                let program = p
                    .steps
                    .iter()
                    .map(|&(op, a, b)| {
                        serde_json::from_value(
                            serde_json::json!({"op":OPS[op],"args":[arg(a),arg(b)]}),
                        )
                    })
                    .collect::<std::result::Result<Vec<Instruction>, _>>()?;
                Ok(ProgramCandidate {
                    score: p.score,
                    likelihood: p.likelihood,
                    program,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        if self.schema != "ALR-NATIVE-PROGRAM-1" {
            proposals.retain(|p| {
                execute_numeric(&NumericProgram {
                    records: records.to_vec(),
                    program: p.program.clone(),
                })
                .is_ok_and(|r| {
                    r.used_steps.len() == p.program.len()
                        && r.final_source_spans
                            .iter()
                            .any(|s| records[s.record].id != "question")
                })
            });
            proposals.truncate(WIDTH * 2);
        }
        Ok(proposals)
    }
    /// Rank alternative complete interpretations with the same shared
    /// encoder and verifier used by native generation. Gold is not an input.
    pub fn rank_programs(
        &self,
        graph: &NativeGraph,
        records: &[NumericRecord],
        question: &str,
        programs: &[Vec<Instruction>],
    ) -> Result<Vec<ProgramCandidate>> {
        ensure!(programs.len() <= 128, "candidate budget");
        let (f, ms) = self.extract(graph, records, question)?;
        self.rank_extracted(&f, &ms, records, question, programs)
    }
    pub fn rank_table_programs(
        &self,
        graph: &NativeGraph,
        records: &[NumericRecord],
        question: &str,
        tables: (&[TableRecordLayout], TableFeatureMode),
        programs: &[Vec<Instruction>],
    ) -> Result<Vec<ProgramCandidate>> {
        ensure!(programs.len() <= 128, "candidate budget");
        let (f, ms) = self.extract_with_tables(graph, records, question, Some(tables))?;
        self.rank_extracted(&f, &ms, records, question, programs)
    }
    fn rank_extracted(
        &self,
        f: &ProgramFeatures,
        ms: &[Mention],
        records: &[NumericRecord],
        question: &str,
        programs: &[Vec<Instruction>],
    ) -> Result<Vec<ProgramCandidate>> {
        if let Some(planner) = &self.template_planner {
            return planner.rank(f, ms, records, question, programs);
        }
        let (q, initial, base) = self.begin(f)?;
        let mut result = Vec::new();
        for program in programs {
            if !(1..=6).contains(&program.len()) {
                continue;
            }
            let Ok(replay) = execute_numeric(&NumericProgram {
                records: records.to_vec(),
                program: program.clone(),
            }) else {
                continue;
            };
            if self.schema != "ALR-NATIVE-PROGRAM-1"
                && (replay.used_steps.len() != program.len()
                    || !replay
                        .final_source_spans
                        .iter()
                        .any(|s| records[s.record].id != "question"))
            {
                continue;
            }
            let mut state = initial.clone();
            let mut mem = Vec::new();
            let mut likelihood = 0.;
            let mut valid = true;
            for ins in program {
                let op = match ins.op {
                    Operation::Add => 0,
                    Operation::Subtract => 1,
                    Operation::Multiply => 2,
                    Operation::Divide => 3,
                    Operation::Greater => 4,
                    _ => {
                        valid = false;
                        break;
                    }
                };
                let resolve = |a: &Operand| match a {
                    Operand::Source { record, start, end } => ms
                        .iter()
                        .position(|m| m.matches_source(*record, *start, *end)),
                    Operand::Constant { value } => CONSTANTS
                        .iter()
                        .position(|v| v == value)
                        .map(|i| ms.len() + i),
                    Operand::Step { index } => (*index < mem.len()).then_some(base.len() + index),
                };
                let (Some(ia), Some(ib)) = (resolve(&ins.args[0]), resolve(&ins.args[1])) else {
                    valid = false;
                    break;
                };
                let c: Vec<_> = base.iter().chain(&mem).collect();
                let a = c[ia];
                let b = c[ib];
                if self.schema == "ALR-NATIVE-PROGRAM-4" {
                    likelihood += self.joint_actions(&state, &c, !mem.is_empty())
                        [Self::pair_index(op, ia, ib, c.len())];
                } else if self.schema != "ALR-NATIVE-PROGRAM-1" {
                    let z = logs(self.linear("operation", &state));
                    let oe = self.t("ops.weight").row(op, 16);
                    let l = self.linear("left", &cat(&[&state, oe]));
                    let r = self.linear("right", &cat(&[&state, oe, a]));
                    let ls = logs(self.pointer_logits(&c, &l));
                    let rs = logs(self.pointer_logits(&c, &r));
                    likelihood += z[op] + ls[ia] + rs[ib];
                }
                let (st, v) = self.step(&q, &state, op, a, b);
                state = st;
                mem.push(v);
            }
            if valid {
                if self.schema != "ALR-NATIVE-PROGRAM-1"
                    && !matches!(program.last().map(|p| p.op), Some(Operation::Greater))
                {
                    likelihood += if self.schema == "ALR-NATIVE-PROGRAM-4" {
                        let c: Vec<_> = base.iter().chain(&mem).collect();
                        self.joint_actions(&state, &c, true)[OPS.len() * c.len() * c.len()]
                    } else {
                        logs(self.linear("operation", &state))[5]
                    };
                }
                let score =
                    self.rank_score(self.complete(&q, &state, &mem), likelihood, program.len());
                if score.is_finite() {
                    result.push(ProgramCandidate {
                        score,
                        likelihood,
                        program: program.clone(),
                    });
                }
            }
        }
        result.sort_by(|a, b| b.score.total_cmp(&a.score));
        Ok(result)
    }
    pub fn execute_candidates(
        &self,
        records: &[NumericRecord],
        proposals: Vec<ProgramCandidate>,
    ) -> Vec<ExecutedCandidate> {
        proposals
            .into_iter()
            .filter_map(|proposal| {
                let replay = execute_numeric(&NumericProgram {
                    records: records.to_vec(),
                    program: proposal.program.clone(),
                })
                .ok()?;
                Some(ExecutedCandidate { proposal, replay })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn representation_graph() -> NativeGraph {
        let mut tensors = serde_json::Map::new();
        let mut tensor = |name: String, shape: &[usize]| {
            tensors.insert(
                name,
                serde_json::json!({
                    "shape":shape,"values":vec![0_f32;shape.iter().product::<usize>()]
                }),
            );
        };
        for (name, shape) in [
            ("parser.word.weight", vec![3, 48]),
            ("parser.char.weight", vec![4096, 32]),
            ("parser.language.weight", vec![2, 8]),
            ("parser.arc", vec![64, 64]),
            ("length.weight", vec![25, 8]),
            ("role", vec![7, 64]),
        ] {
            tensor(name.into(), &shape);
        }
        for (name, output, input) in [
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
            tensor(format!("{name}.weight"), &[output, input]);
            tensor(format!("{name}.bias"), &[output]);
        }
        for layer in 0..2 {
            for reverse in ["", "_reverse"] {
                for (name, shape) in [
                    ("weight_ih", vec![192, if layer == 0 { 88 } else { 128 }]),
                    ("weight_hh", vec![192, 64]),
                    ("bias_ih", vec![192]),
                    ("bias_hh", vec![192]),
                ] {
                    tensor(format!("parser.context.{name}_l{layer}{reverse}"), &shape);
                }
            }
        }
        let bytes = serde_json::to_vec(&serde_json::json!({
            "schema":"ALR-NATIVE-GRAPH-1","vocabulary":{},"tensors":tensors
        }))
        .unwrap();
        NativeGraph::load(&bytes, &hex::encode(Sha256::digest(&bytes))).unwrap()
    }

    fn representation_model(
        graph: &NativeGraph,
        mode: Option<TableFeatureMode>,
    ) -> NativeProgramModel {
        let representation = mode.map(|mode| {
            serde_json::json!({
                "schema":"ALR-NUMERIC-TABLE-REPRESENTATION-1","mode":mode
            })
        });
        let planner = crate::research_native_numeric_template::tests::load_fixture(
            &graph.artifact_sha256,
            representation,
        )
        .unwrap();
        NativeProgramModel {
            schema: "ALR-NATIVE-PROGRAM-1".into(),
            graph_sha256: graph.artifact_sha256.clone(),
            tensors: BTreeMap::new(),
            template_planner: None,
        }
        .with_template_planner(planner)
        .unwrap()
    }

    #[test]
    fn bound_templates_reject_raw_and_mismatched_entry_points_before_encoding() {
        let graph = representation_graph();
        for mode in [TableFeatureMode::Aliases, TableFeatureMode::Axes] {
            let model = representation_model(&graph, Some(mode));
            let wrong = if mode == TableFeatureMode::Axes {
                TableFeatureMode::Aliases
            } else {
                TableFeatureMode::Axes
            };
            // Invalid records and an empty question also prove the representation
            // guard runs before source parsing or encoder computation.
            let errors = [
                model.features(&graph, &[], "").unwrap_err(),
                model.propose(&graph, &[], "").unwrap_err(),
                model.rank_programs(&graph, &[], "", &[]).unwrap_err(),
                model
                    .table_features(&graph, &[], "", &[], wrong)
                    .unwrap_err(),
                model
                    .propose_table(&graph, &[], "", &[], wrong)
                    .unwrap_err(),
                model
                    .rank_table_programs(&graph, &[], "", (&[], wrong), &[])
                    .unwrap_err(),
            ];
            for error in errors {
                assert_eq!(
                    error.to_string(),
                    "numeric template representation mode mismatch"
                );
            }
        }
    }

    #[test]
    fn matching_representation_preserves_text_transfer_and_legacy_feature_math() {
        let graph = representation_graph();
        let records: Vec<NumericRecord> = vec![serde_json::from_value(serde_json::json!({
            "id":"source","text":"2 3","sha256":digest("2 3")
        }))
        .unwrap()];
        let legacy = representation_model(&graph, None);
        let expected = legacy.features(&graph, &records, "total").unwrap();
        let original = legacy.propose(&graph, &records, "total").unwrap();
        assert!(!original.is_empty());
        let programs: Vec<_> = original.iter().map(|p| p.program.clone()).collect();
        let original_rank = legacy
            .rank_programs(&graph, &records, "total", &programs)
            .unwrap();
        for mode in [TableFeatureMode::Aliases, TableFeatureMode::Axes] {
            let bound = representation_model(&graph, Some(mode));
            // Empty layouts are legitimate explicit table-mode text transfer;
            // the declared mode cannot be inferred from the presence of cells.
            for model in [&legacy, &bound] {
                let actual = model
                    .table_features(&graph, &records, "total", &[], mode)
                    .unwrap();
                assert_eq!(actual.q, expected.q);
                assert_eq!(actual.n, expected.n);
                let proposed = model
                    .propose_table(&graph, &records, "total", &[], mode)
                    .unwrap();
                assert_eq!(
                    serde_json::to_value(&proposed).unwrap(),
                    serde_json::to_value(&original).unwrap()
                );
                let ranked = model
                    .rank_table_programs(&graph, &records, "total", (&[], mode), &programs)
                    .unwrap();
                assert_eq!(
                    serde_json::to_value(&ranked).unwrap(),
                    serde_json::to_value(&original_rank).unwrap()
                );
            }
        }
    }

    #[test]
    fn table_inference_keeps_the_exact_canonical_mention_budget() {
        for count in [MAX_NUMBERS, MAX_NUMBERS + 1] {
            let text = vec!["10"; count].join(" ; ");
            let records: Vec<NumericRecord> = vec![serde_json::from_value(serde_json::json!({
                "id":"values","text":text,"sha256":digest(&text)
            }))
            .unwrap()];
            let tables = ValidatedTables::new(&records, &[]).unwrap();
            let accepted = table_mentions(&records, &tables, TableFeatureMode::Axes, true);
            assert_eq!(accepted.is_ok(), count <= MAX_NUMBERS);
            let inventory = table_inventory(&records, &[]).unwrap();
            assert_eq!(inventory["canonical_mentions"], count);
            assert_eq!(inventory["within_budget"], count <= MAX_NUMBERS);
        }
    }
    #[test]
    fn table_alias_inventory_retains_old_program_spans_without_merging_values() {
        let header = "header: Metric ; header: 2025";
        let data = "row: Revenue ; 2025: 10 ; 2025: 10";
        let records: Vec<NumericRecord> = [("header", header), ("data", data)]
            .into_iter()
            .map(|(id, text)| {
                serde_json::from_value(serde_json::json!({
                    "id":id,"text":text,"sha256":digest(text)
                }))
                .unwrap()
            })
            .collect();
        let cell = |row, column, text: &str, source: &str, offset| {
            let start = offset + source[offset..].find(text).unwrap();
            crate::research_table_cells::TableCell {
                row,
                column,
                utf8_range: [start, start + text.len()],
                cell: text.into(),
            }
        };
        let layouts = vec![
            TableRecordLayout {
                record: 0,
                table_id: "t".into(),
                cells: vec![
                    cell(0, 0, "Metric", header, 0),
                    cell(0, 1, "2025", header, 0),
                ],
            },
            TableRecordLayout {
                record: 1,
                table_id: "t".into(),
                cells: vec![
                    cell(1, 0, "Revenue", data, 0),
                    cell(0, 1, "2025", data, 0),
                    cell(1, 1, "10", data, 0),
                    // A repeated header within this source aliases the same
                    // original cell; the following unmapped number stays raw.
                    cell(0, 1, "2025", data, 20),
                ],
            },
        ];
        let tables = ValidatedTables::new(&records, &layouts).unwrap();
        let original = mentions(&records).unwrap();
        let (canonical, raw) =
            table_mentions(&records, &tables, TableFeatureMode::Axes, true).unwrap();
        assert_eq!(original.len(), 5);
        assert_eq!((raw, canonical.len()), (5, 3));
        assert_eq!(canonical[0].aliases.len(), 3);
        for source in &original {
            assert_eq!(
                canonical
                    .iter()
                    .filter(|m| m.matches_source(source.record, source.start, source.end))
                    .count(),
                1
            );
        }
        assert!(canonical[1].table.is_some());
        assert!(canonical[2].table.is_none());
        assert_ne!(canonical[1].start, canonical[2].start);
        let (aliases, _) =
            table_mentions(&records, &tables, TableFeatureMode::Aliases, true).unwrap();
        assert!(aliases.iter().all(|m| m.table.is_none()));
        assert_eq!(aliases.len(), canonical.len());
        let inventory = table_inventory(&records, &layouts).unwrap();
        assert_eq!(inventory["within_budget"], true);
        assert_eq!(inventory["mentions"][1]["table"]["row_label"], "Revenue");
    }
    #[test]
    fn joint_pair_indices_only_canonicalize_commutative_operations() {
        for op in 0..OPS.len() {
            let a = NativeProgramModel::pair_index(op, 2, 5, 9);
            let b = NativeProgramModel::pair_index(op, 5, 2, 9);
            assert_eq!(a == b, matches!(op, 0 | 2));
        }
    }
    #[test]
    fn bounded_top_is_exact_even_for_ties_and_masked_actions() {
        let scores = [1., 0., 1., f32::NEG_INFINITY, 3., 3., 2.];
        assert_eq!(top(&scores, 4), [4, 5, 6, 0]);
        assert_eq!(top(&scores, 20), [4, 5, 6, 0, 2, 1, 3]);
        assert!(top(&scores, 0).is_empty());
    }
}
