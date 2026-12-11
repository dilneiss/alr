//! Induced complete numeric program structures with joint source binding.
//! A learned score is never an entailment certificate. Original source
//! pointers and exact arithmetic remain mandatory for every proposal.
use super::research_native_program::{
    Mention, ProgramCandidate, ProgramFeatures, TableFeatureMode, CONSTANTS, OPS,
};
use crate::research_native_graph::{dot, softmax, Tensor};
use crate::research_numeric_program::{
    execute_numeric, Instruction, NumericProgram, NumericRecord, Operand, Operation,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const D: usize = 64;
const R: usize = 16;
const LEX: usize = 256;
type Vector = Vec<f32>;
type Rows = Vec<Vector>;
type Shape = Vec<(usize, (usize, usize), (usize, usize))>;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlannerRepresentation {
    schema: String,
    mode: TableFeatureMode,
}
impl PlannerRepresentation {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.schema == "ALR-NUMERIC-TABLE-REPRESENTATION-1",
            "numeric template representation schema mismatch"
        );
        Ok(())
    }
}

fn deserialize_representation<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<PlannerRepresentation>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    // Only absence denotes a legacy artifact. Explicit null or malformed
    // metadata must not silently erase a declared representation contract.
    PlannerRepresentation::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeNumericTemplate {
    schema: String,
    graph_sha256: String,
    #[serde(default, deserialize_with = "deserialize_representation")]
    representation: Option<PlannerRepresentation>,
    templates: Vec<Shape>,
    tensors: BTreeMap<String, Tensor>,
}
struct Encoded {
    context: Vector,
    mentions: Rows,
    rank: Vector,
}
struct Binding {
    unary: Rows,
    left: Rows,
    right: Rows,
    gate: Vec<Rows>,
    probability: Rows,
}
fn cat(xs: &[&[f32]]) -> Vector {
    xs.iter().flat_map(|x| x.iter().copied()).collect()
}
fn mean(xs: &[Vector]) -> Vector {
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
fn top(xs: &[f32], k: usize) -> Vec<usize> {
    let mut ids: Vec<_> = (0..xs.len()).collect();
    ids.sort_by(|&a, &b| xs[b].total_cmp(&xs[a]).then_with(|| a.cmp(&b)));
    ids.truncate(k);
    ids
}
fn normalized(mut x: Vector) -> Vector {
    softmax(&mut x);
    x
}
fn logs(x: Vector) -> Vector {
    let max = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let z = max + x.iter().map(|v| (*v - max).exp()).sum::<f32>().ln();
    x.into_iter().map(|v| v - z).collect()
}
fn hash(bytes: &[u8]) -> u32 {
    bytes.iter().fold(2166136261u32, |h, b| {
        (h ^ u32::from(*b)).wrapping_mul(16777619)
    })
}
fn lexical(text: &str, limit: usize, tail: bool) -> Vector {
    let mut words = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if !b.is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let start = i;
        let digit = b.is_ascii_digit();
        i += 1;
        while i < bytes.len()
            && if digit {
                bytes[i].is_ascii_digit()
            } else {
                bytes[i].is_ascii_alphabetic()
            }
        {
            i += 1;
        }
        words.push(if digit {
            vec![b'#']
        } else {
            bytes[start..i].iter().map(u8::to_ascii_lowercase).collect()
        });
    }
    let words = if tail {
        &words[words.len().saturating_sub(limit)..]
    } else {
        &words[..words.len().min(limit)]
    };
    let mut out = vec![0.; LEX];
    let mut add = |bytes: &[u8]| {
        let h = hash(bytes);
        out[h as usize % LEX] += if h & 0x80000000 != 0 { 1. } else { -1. };
    };
    for w in words {
        let mut u = b"u:".to_vec();
        u.extend(w);
        add(&u);
        let mut z = vec![b'^'];
        z.extend(w);
        z.push(b'$');
        for g in z.windows(3) {
            let mut u = b"g:".to_vec();
            u.extend(g);
            add(&u);
        }
    }
    for pair in words.windows(2) {
        let mut u = b"b:".to_vec();
        u.extend(&pair[0]);
        u.push(b':');
        u.extend(&pair[1]);
        add(&u);
    }
    let norm = dot(&out, &out).sqrt().max(1.);
    for x in &mut out {
        *x /= norm;
    }
    out
}
fn shape_slots(shape: &Shape) -> Result<usize> {
    ensure!((1..=6).contains(&shape.len()), "template step budget");
    let mut slots = BTreeSet::new();
    for (i, (op, a, b)) in shape.iter().enumerate() {
        ensure!(
            *op < OPS.len() && (*op != 4 || i + 1 == shape.len()),
            "invalid template operation"
        );
        for (k, v) in [a, b] {
            match k {
                0 => {
                    ensure!(*v < 12, "template slot budget");
                    slots.insert(*v);
                }
                1 => ensure!(*v < CONSTANTS.len(), "template constant index"),
                2 => ensure!(*v < i, "template forward reference"),
                _ => anyhow::bail!("unknown template operand"),
            }
        }
    }
    ensure!(
        !slots.is_empty() && slots.iter().copied().eq(0..slots.len()),
        "noncanonical template slots"
    );
    let mut used = BTreeSet::new();
    let mut stack = vec![shape.len() - 1];
    while let Some(i) = stack.pop() {
        if used.insert(i) {
            for (k, v) in [shape[i].1, shape[i].2] {
                if k == 2 {
                    stack.push(v);
                }
            }
        }
    }
    ensure!(used.len() == shape.len(), "dead template instruction");
    Ok(slots.len())
}
impl NativeNumericTemplate {
    pub fn load(bytes: &[u8], expected: &str, graph_sha: &str) -> Result<Self> {
        ensure!(
            bytes.len() <= 16 * 1024 * 1024 && hex::encode(Sha256::digest(bytes)) == expected,
            "numeric template identity mismatch"
        );
        let m: Self = serde_json::from_slice(bytes)?;
        ensure!(
            m.schema == "ALR-NATIVE-NUMERIC-TEMPLATE-1" && m.graph_sha256 == graph_sha,
            "numeric template encoder mismatch"
        );
        if let Some(representation) = &m.representation {
            representation.validate()?;
        }
        let n = m.templates.len();
        ensure!((1..=1024).contains(&n), "template inventory budget");
        let mut seen = BTreeSet::new();
        for shape in &m.templates {
            shape_slots(shape)?;
            ensure!(seen.insert(shape), "duplicate template");
        }
        let layers = [
            ("query", 64, 384),
            ("mention", 64, 1094),
            ("att", 1, 64),
            ("context", 64, 128),
            ("template_rank", n, 64),
            ("slot_query", 64, 144),
            ("left", 16, 64),
            ("right", 16, 64),
            ("gate", 16, 128),
            ("compose", 64, 272),
            ("final", 1, 192),
        ];
        ensure!(
            m.tensors.len() == layers.len() * 2 + 4,
            "template tensor inventory"
        );
        for (name, o, i) in layers {
            m.tensors
                .get(&format!("{name}.weight"))
                .context("missing template weight")?
                .check(&[o, i])?;
            m.tensors
                .get(&format!("{name}.bias"))
                .context("missing template bias")?
                .check(&[o])?;
        }
        for (name, shape) in [
            ("templates.weight", [n, 64]),
            ("slots.weight", [12, 16]),
            ("ops.weight", [5, 16]),
            ("constants.weight", [16, 64]),
        ] {
            m.tensors
                .get(name)
                .context("missing template embedding")?
                .check(&shape)?;
        }
        Ok(m)
    }
    pub(crate) fn matches(&self, graph: &str) -> bool {
        self.graph_sha256 == graph
    }
    pub(crate) fn require_representation(&self, requested: Option<TableFeatureMode>) -> Result<()> {
        if let Some(representation) = &self.representation {
            representation.validate()?;
            ensure!(
                requested == Some(representation.mode),
                "numeric template representation mode mismatch"
            );
        }
        Ok(())
    }
    fn t(&self, n: &str) -> &Tensor {
        &self.tensors[n]
    }
    fn linear(&self, n: &str, x: &[f32]) -> Vector {
        let w = self.t(&format!("{n}.weight"));
        let b = self.t(&format!("{n}.bias"));
        b.values
            .iter()
            .enumerate()
            .map(|(i, b)| dot(w.row(i, x.len()), x) + b)
            .collect()
    }
    fn layer(&self, n: &str, x: &[f32]) -> Vector {
        self.linear(n, x).into_iter().map(f32::tanh).collect()
    }
    fn encode(
        &self,
        f: &ProgramFeatures,
        ms: &[Mention],
        records: &[NumericRecord],
        question: &str,
    ) -> Result<Encoded> {
        ensure!(
            f.q.len() == 128
                && !ms.is_empty()
                && ms.len() == f.n.len()
                && f.n.iter().all(|x| x.len() == 518),
            "template feature inventory"
        );
        let q = self.layer("query", &cat(&[&f.q, &lexical(question, 64, false)]));
        let mut mentions = Vec::new();
        for (m, n) in ms.iter().zip(&f.n) {
            let text = &records[m.record].text;
            let (a, b) = if let Some(table) = &m.table {
                let mut before = vec![0.; LEX];
                for axis in [
                    lexical(&table.row_label, 8, false),
                    lexical(&table.column_label, 8, false),
                    lexical(&table.cell_prefix, 8, true),
                ] {
                    for (a, b) in before.iter_mut().zip(axis) {
                        *a += b;
                    }
                }
                let norm = dot(&before, &before).sqrt().max(1.);
                for x in &mut before {
                    *x /= norm;
                }
                (before, lexical(&table.cell_suffix, 24, false))
            } else {
                (
                    lexical(&text[..m.start], 24, true),
                    lexical(&text[m.end..], 24, false),
                )
            };
            mentions.push(self.layer("mention", &cat(&[n, &a, &b, &q])));
        }
        let weights = normalized(mentions.iter().map(|h| self.linear("att", h)[0]).collect());
        let mut pooled = vec![0.; D];
        for (h, w) in mentions.iter().zip(weights) {
            for (a, b) in pooled.iter_mut().zip(h) {
                *a += w * b;
            }
        }
        let context = self.layer("context", &cat(&[&q, &pooled]));
        let rank = logs(self.linear("template_rank", &context));
        Ok(Encoded {
            context,
            mentions,
            rank,
        })
    }
    fn bind(&self, e: &Encoded, t: usize, n: usize) -> Binding {
        let te = self.t("templates.weight").row(t, D);
        let q: Rows = (0..n)
            .map(|i| {
                self.layer(
                    "slot_query",
                    &cat(&[&e.context, te, self.t("slots.weight").row(i, 16)]),
                )
            })
            .collect();
        let unary: Rows = q
            .iter()
            .map(|x| e.mentions.iter().map(|h| dot(x, h) / 8.).collect())
            .collect();
        let left: Rows = e.mentions.iter().map(|h| self.linear("left", h)).collect();
        let right: Rows = e.mentions.iter().map(|h| self.linear("right", h)).collect();
        let gate: Vec<Rows> = q
            .iter()
            .enumerate()
            .map(|(i, a)| {
                q.iter()
                    .enumerate()
                    .map(|(j, b)| {
                        if i == j {
                            vec![0.; R]
                        } else {
                            self.layer("gate", &cat(&[a, b]))
                        }
                    })
                    .collect()
            })
            .collect();
        let mut probability: Rows = unary.iter().cloned().map(normalized).collect();
        let scale = 2. * (R as f32).sqrt() * n.saturating_sub(1).max(1) as f32;
        for _ in 0..2 {
            let expectation = |features: &Rows| -> Rows {
                probability
                    .iter()
                    .map(|w| {
                        let mut z = vec![0.; R];
                        for (f, w) in features.iter().zip(w) {
                            for (a, b) in z.iter_mut().zip(f) {
                                *a += w * b;
                            }
                        }
                        z
                    })
                    .collect()
            };
            let el = expectation(&left);
            let er = expectation(&right);
            probability = (0..n)
                .map(|i| {
                    let mut gl = vec![0.; R];
                    let mut gr = vec![0.; R];
                    for j in 0..n {
                        for k in 0..R {
                            gl[k] += gate[i][j][k] * er[j][k];
                            gr[k] += gate[j][i][k] * el[j][k];
                        }
                    }
                    normalized(
                        (0..e.mentions.len())
                            .map(|j| {
                                unary[i][j] + (dot(&gl, &left[j]) + dot(&gr, &right[j])) / scale
                            })
                            .collect(),
                    )
                })
                .collect();
        }
        Binding {
            unary,
            left,
            right,
            gate,
            probability,
        }
    }
    fn pair(b: &Binding, i: usize, j: usize, a: usize, c: usize) -> f32 {
        let sum = (0..R)
            .map(|k| {
                b.left[a][k] * b.gate[i][j][k] * b.right[c][k]
                    + b.left[c][k] * b.gate[j][i][k] * b.right[a][k]
            })
            .sum::<f32>();
        sum / (2. * (R as f32).sqrt() * b.unary.len().saturating_sub(1).max(1) as f32)
    }
    fn score(&self, e: &Encoded, t: usize, b: &Binding, a: &[usize]) -> f32 {
        let n = a.len();
        let unary = (0..n).map(|i| b.unary[i][a[i]]).sum::<f32>() / n as f32;
        let mut pair = 0.;
        for i in 0..n {
            for j in 0..i {
                pair += Self::pair(b, i, j, a[i], a[j]);
            }
        }
        pair /= n as f32;
        let mut nodes: Rows = vec![];
        for (op, x, y) in &self.templates[t] {
            let resolve = |(k, v): (usize, usize)| -> &[f32] {
                match k {
                    0 => &e.mentions[a[v]],
                    1 => self.t("constants.weight").row(v, D),
                    _ => &nodes[v],
                }
            };
            let l = resolve(*x);
            let r = resolve(*y);
            let product: Vector = l.iter().zip(r).map(|(a, b)| a * b).collect();
            let (x, y) = if matches!(*op, 0 | 2) {
                (
                    l.iter().zip(r).map(|(a, b)| a + b).collect(),
                    l.iter().zip(r).map(|(a, b)| (a - b).abs()).collect(),
                )
            } else {
                (l.to_vec(), r.to_vec())
            };
            nodes.push(self.layer(
                "compose",
                &cat(&[
                    &e.context,
                    &x,
                    &y,
                    &product,
                    self.t("ops.weight").row(*op, 16),
                ]),
            ));
        }
        e.rank[t]
            + unary
            + pair
            + self.linear(
                "final",
                &cat(&[
                    &e.context,
                    nodes.last().expect("validated shape"),
                    &mean(&nodes),
                ]),
            )[0]
    }
    fn assignments(b: &Binding) -> Vec<Vec<usize>> {
        let n = b.unary.len();
        let choices: Vec<_> = b.probability.iter().map(|v| top(v, 12)).collect();
        let mut beam = vec![(0., Vec::<usize>::new())];
        for (i, candidates) in choices.iter().enumerate() {
            let mut next = Vec::new();
            for (score, a) in &beam {
                for &j in candidates {
                    if a.contains(&j) {
                        continue;
                    }
                    let p = a
                        .iter()
                        .enumerate()
                        .map(|(k, &x)| Self::pair(b, i, k, j, x))
                        .sum::<f32>();
                    let mut x = a.clone();
                    x.push(j);
                    next.push((score + b.unary[i][j] + p, x));
                }
            }
            next.sort_by(|a, b| b.0.total_cmp(&a.0));
            next.truncate(8);
            beam = next;
        }
        let mut out = BTreeSet::new();
        for (_, mut a) in beam {
            for _ in 0..2 {
                for i in 0..n {
                    let mut best = None;
                    for &j in &choices[i] {
                        if a.iter().enumerate().any(|(k, &x)| k != i && x == j) {
                            continue;
                        }
                        let s = b.unary[i][j]
                            + a.iter()
                                .enumerate()
                                .filter(|(k, _)| *k != i)
                                .map(|(k, &x)| Self::pair(b, i, k, j, x))
                                .sum::<f32>();
                        if best.is_none_or(|(v, k): (f32, usize)| s > v || s == v && j < k) {
                            best = Some((s, j));
                        }
                    }
                    if let Some((_, j)) = best {
                        a[i] = j;
                    }
                }
            }
            out.insert(a);
        }
        out.into_iter().collect()
    }
    fn program(&self, t: usize, a: &[usize], ms: &[Mention]) -> Result<Vec<Instruction>> {
        let arg = |(k, v): (usize, usize)| match k {
            0 => {
                let m = &ms[a[v]];
                Operand::Source {
                    record: m.record,
                    start: m.start,
                    end: m.end,
                }
            }
            1 => Operand::Constant {
                value: CONSTANTS[v],
            },
            _ => Operand::Step { index: v },
        };
        self.templates[t]
            .iter()
            .map(|(op, x, y)| {
                Ok(serde_json::from_value(
                    serde_json::json!({"op":OPS[*op],"args":[arg(*x),arg(*y)]}),
                )?)
            })
            .collect()
    }
    pub(crate) fn propose(
        &self,
        f: &ProgramFeatures,
        ms: &[Mention],
        records: &[NumericRecord],
        question: &str,
    ) -> Result<Vec<ProgramCandidate>> {
        let e = self.encode(f, ms, records, question)?;
        let mut out = Vec::new();
        for t in top(&e.rank, 16) {
            let n = shape_slots(&self.templates[t])?;
            if n > ms.len() {
                continue;
            }
            let b = self.bind(&e, t, n);
            for a in Self::assignments(&b) {
                let program = self.program(t, &a, ms)?;
                if !execute_numeric(&NumericProgram {
                    records: records.to_vec(),
                    program: program.clone(),
                })
                .is_ok_and(|r| {
                    r.used_steps.len() == program.len()
                        && r.final_source_spans
                            .iter()
                            .any(|s| records[s.record].id != "question")
                }) {
                    continue;
                }
                let score = self.score(&e, t, &b, &a);
                ensure!(score.is_finite(), "nonfinite template score");
                out.push(ProgramCandidate {
                    score,
                    likelihood: e.rank[t],
                    program,
                });
            }
        }
        out.sort_by(|a, b| b.score.total_cmp(&a.score));
        out.truncate(24);
        Ok(out)
    }
    pub(crate) fn rank(
        &self,
        f: &ProgramFeatures,
        ms: &[Mention],
        records: &[NumericRecord],
        question: &str,
        programs: &[Vec<Instruction>],
    ) -> Result<Vec<ProgramCandidate>> {
        ensure!(programs.len() <= 128, "candidate budget");
        let e = self.encode(f, ms, records, question)?;
        let mut out = Vec::new();
        for p in programs {
            if !execute_numeric(&NumericProgram {
                records: records.to_vec(),
                program: p.clone(),
            })
            .is_ok_and(|r| {
                r.used_steps.len() == p.len()
                    && r.final_source_spans
                        .iter()
                        .any(|s| records[s.record].id != "question")
            }) {
                continue;
            }
            let mut assignment = Vec::new();
            let mut shape = Vec::new();
            let mut valid = true;
            for ins in p {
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
                let mut args = Vec::new();
                for a in &ins.args {
                    let arg = match a {
                        Operand::Source { record, start, end } => ms
                            .iter()
                            .position(|m| m.matches_source(*record, *start, *end))
                            .map(|v| {
                                let j =
                                    assignment.iter().position(|x| *x == v).unwrap_or_else(|| {
                                        assignment.push(v);
                                        assignment.len() - 1
                                    });
                                (0, j)
                            }),
                        Operand::Constant { value } => {
                            CONSTANTS.iter().position(|v| v == value).map(|v| (1, v))
                        }
                        Operand::Step { index } => Some((2, *index)),
                    };
                    let Some(arg) = arg else {
                        valid = false;
                        break;
                    };
                    args.push(arg);
                }
                if !valid {
                    break;
                }
                shape.push((op, args[0], args[1]));
            }
            if !valid {
                continue;
            }
            if let Some(t) = self.templates.iter().position(|s| s == &shape) {
                let b = self.bind(&e, t, assignment.len());
                let score = self.score(&e, t, &b, &assignment);
                ensure!(score.is_finite(), "nonfinite template score");
                out.push(ProgramCandidate {
                    score,
                    likelihood: e.rank[t],
                    program: p.clone(),
                });
            }
        }
        out.sort_by(|a, b| b.score.total_cmp(&a.score));
        Ok(out)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn load_fixture(
        graph_sha: &str,
        representation: Option<serde_json::Value>,
    ) -> Result<NativeNumericTemplate> {
        let mut tensors = serde_json::Map::new();
        let mut tensor = |name: String, shape: &[usize]| {
            tensors.insert(
                name,
                serde_json::json!({
                    "shape":shape,"values":vec![0_f32;shape.iter().product::<usize>()]
                }),
            );
        };
        for (name, output, input) in [
            ("query", 64, 384),
            ("mention", 64, 1094),
            ("att", 1, 64),
            ("context", 64, 128),
            ("template_rank", 1, 64),
            ("slot_query", 64, 144),
            ("left", 16, 64),
            ("right", 16, 64),
            ("gate", 16, 128),
            ("compose", 64, 272),
            ("final", 1, 192),
        ] {
            tensor(format!("{name}.weight"), &[output, input]);
            tensor(format!("{name}.bias"), &[output]);
        }
        for (name, shape) in [
            ("templates.weight", [1, 64]),
            ("slots.weight", [12, 16]),
            ("ops.weight", [5, 16]),
            ("constants.weight", [16, 64]),
        ] {
            tensor(name.into(), &shape);
        }
        let mut artifact = serde_json::json!({
            "schema":"ALR-NATIVE-NUMERIC-TEMPLATE-1",
            "graph_sha256":graph_sha,
            "templates":[[[0,[0,0],[0,1]]]],
            "tensors":tensors
        });
        if let Some(representation) = representation {
            artifact["representation"] = representation;
        }
        let bytes = serde_json::to_vec(&artifact)?;
        NativeNumericTemplate::load(&bytes, &hex::encode(Sha256::digest(&bytes)), graph_sha)
    }

    #[test]
    fn representation_metadata_is_validated_when_the_artifact_loads() {
        for invalid in [
            serde_json::json!({"schema":"unknown","mode":"axes"}),
            serde_json::json!({"schema":"ALR-NUMERIC-TABLE-REPRESENTATION-1","mode":"raw"}),
            serde_json::json!({"schema":"ALR-NUMERIC-TABLE-REPRESENTATION-1"}),
            serde_json::json!({"schema":"ALR-NUMERIC-TABLE-REPRESENTATION-1","mode":"axes","trusted":true}),
            serde_json::Value::Null,
        ] {
            assert!(load_fixture("graph", Some(invalid)).is_err());
        }
        let legacy = load_fixture("graph", None).unwrap();
        for mode in [
            None,
            Some(TableFeatureMode::Aliases),
            Some(TableFeatureMode::Axes),
        ] {
            assert!(legacy.require_representation(mode).is_ok());
        }
        for mode in [TableFeatureMode::Aliases, TableFeatureMode::Axes] {
            let bound = load_fixture(
                "graph",
                Some(serde_json::json!({
                    "schema":"ALR-NUMERIC-TABLE-REPRESENTATION-1","mode":mode
                })),
            )
            .unwrap();
            assert!(bound.require_representation(Some(mode)).is_ok());
            assert!(bound.require_representation(None).is_err());
        }
    }

    #[test]
    fn templates_reject_dead_and_forward_dependencies() {
        assert!(shape_slots(&vec![(0, (0, 0), (0, 1)), (3, (2, 0), (0, 2))]).is_ok());
        assert!(shape_slots(&vec![(0, (0, 0), (0, 1)), (3, (0, 1), (0, 2))]).is_err());
        assert!(shape_slots(&vec![(0, (2, 0), (0, 0))]).is_err());
    }
    #[test]
    fn lexical_residual_preserves_context_not_numeric_identity() {
        assert_eq!(
            lexical("Net 32 income", 24, false),
            lexical("net 902 INCOME", 24, false)
        );
        assert_ne!(
            lexical("input mass", 24, false),
            lexical("output mass", 24, false)
        );
        assert_eq!(lexical("alpha beta", 1, true), lexical("beta", 1, false));
    }
}
