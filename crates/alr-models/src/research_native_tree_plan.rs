//! Hierarchical grammar expansion and globally coupled source-span binding.
//! Research hypotheses only: weak span supervision cannot certify meaning.
use crate::research_native_graph::{dot, softmax, Tensor};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const D: usize = 64;
const R: usize = 16;
const MAX_DEPTH: usize = 12;
type V = Vec<f32>;
type Rows = Vec<V>;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeTreePlanner {
    schema: String,
    logic_sha256: String,
    graph_sha256: String,
    tensors: BTreeMap<String, Tensor>,
}
#[derive(Clone)]
struct Frame {
    kind: usize,
    quantified: usize,
    arity: usize,
    position: usize,
    depth: usize,
    parent: V,
}
struct Encoding {
    text: Rows,
    spans: Rows,
    initial: V,
}
#[derive(Clone)]
struct State {
    lp: f32,
    program: Vec<usize>,
    frames: Vec<Frame>,
    history: V,
    seen: [usize; 2],
    arities: [usize; 8],
}
struct Formula {
    lp: f32,
    slots: BTreeMap<usize, Rows>,
    root: V,
}
struct Binding {
    ids: Vec<usize>,
    positions: Vec<usize>,
    span_vectors: Rows,
    queries: Rows,
    unary: Rows,
    left: Rows,
    right: Rows,
    gates: Vec<Rows>,
    probability: Rows,
}
pub(crate) struct PlannedFormula {
    pub program: Vec<usize>,
    pub assignment: BTreeMap<usize, usize>,
    pub occurrences: BTreeMap<usize, usize>,
    pub score: f32,
}
fn cat(xs: &[&[f32]]) -> V {
    xs.iter().flat_map(|x| x.iter().copied()).collect()
}
fn mean(xs: &[V]) -> V {
    let mut result = vec![0.; D];
    for x in xs {
        for (a, b) in result.iter_mut().zip(x) {
            *a += b;
        }
    }
    for a in &mut result {
        *a /= xs.len().max(1) as f32;
    }
    result
}
fn probs(mut z: V) -> V {
    softmax(&mut z);
    z
}
fn log_probs(z: &[f32]) -> V {
    let max = z.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let sum = z.iter().map(|v| (*v - max).exp()).sum::<f32>().ln() + max;
    z.iter().map(|v| v - sum).collect()
}
fn top(z: &[f32], k: usize) -> Vec<usize> {
    let mut indices: Vec<_> = (0..z.len()).collect();
    indices.sort_by(|&a, &b| z[b].total_cmp(&z[a]).then_with(|| a.cmp(&b)));
    indices.truncate(k);
    indices
}
fn slot(id: usize) -> Option<(usize, usize)> {
    match id {
        17..=24 => Some((0, id - 17)),
        25..=32 => Some((1, id - 25)),
        _ => None,
    }
}
fn legal(frame: &Frame, state: &State) -> Vec<usize> {
    match frame.kind {
        0 if frame.depth >= MAX_DEPTH => vec![11, 12, 13],
        0 => {
            let mut ids: Vec<_> = (5..14).collect();
            if frame.quantified < 3 {
                ids.extend([3, 4]);
            }
            ids
        }
        1 => (17..17 + (state.seen[0] + 1).min(8))
            .filter(|&i| state.arities[i - 17] == 0 || state.arities[i - 17] == frame.arity)
            .collect(),
        _ => (14..14 + frame.quantified)
            .chain(25..25 + (state.seen[1] + 1).min(8))
            .collect(),
    }
}
fn children(frame: &Frame, id: usize, parent: &[f32]) -> Vec<Frame> {
    let make = |kind, quantified, arity, position| Frame {
        kind,
        quantified,
        arity,
        position,
        depth: frame.depth + 1,
        parent: parent.to_vec(),
    };
    if frame.kind != 0 {
        return vec![];
    }
    let q = frame.quantified;
    match id {
        3 | 4 => vec![make(0, q + 1, 0, 0)],
        5 => vec![make(0, q, 0, 0)],
        6..=10 => vec![make(0, q, 0, 0), make(0, q, 0, 1)],
        11..=13 => {
            let mut f = vec![make(1, q, id - 10, 0)];
            for i in 0..id - 10 {
                f.push(make(2, q, 0, i + 1));
            }
            f
        }
        _ => vec![],
    }
}
impl NativeTreePlanner {
    pub fn load(bytes: &[u8], expected: &str, logic_sha: &str, graph_sha: &str) -> Result<Self> {
        ensure!(
            bytes.len() <= 16 * 1024 * 1024 && hex::encode(Sha256::digest(bytes)) == expected,
            "tree planner identity mismatch"
        );
        let m: Self = serde_json::from_slice(bytes)?;
        ensure!(
            matches!(
                m.schema.as_str(),
                "ALR-NATIVE-TREE-PLAN-1" | "ALR-NATIVE-TREE-PLAN-2"
            ) && m.logic_sha256 == logic_sha
                && m.graph_sha256 == graph_sha,
            "tree planner encoder identity mismatch"
        );
        let mut layers = vec![
            ("text", 64, 142),
            ("tq", 32, 64),
            ("tk", 32, 64),
            ("tv", 64, 64),
            ("context", 64, 128),
            ("span", 64, 456),
            ("initial", 64, 64),
            ("query", 64, 152),
            ("node", 64, 128),
            ("op", 33, 64),
            ("child", 64, 96),
            ("history", 64, 128),
            ("slot_query", 64, 96),
            ("left", 16, 64),
            ("right", 16, 64),
            ("gate", 16, 128),
            ("align", 64, 128),
            ("complete", 1, 128),
        ];
        if m.schema == "ALR-NATIVE-TREE-PLAN-2" {
            layers.extend([
                ("occ_query", 64, 160),
                ("occ_span", 64, 64),
                ("occ_left", 16, 64),
                ("occ_right", 16, 64),
                ("occ_gate", 16, 132),
                ("occ_align", 64, 128),
                ("occ_final", 1, 128),
            ]);
        }
        ensure!(
            m.tensors.len() == layers.len() * 2 + 4,
            "tree planner tensor inventory"
        );
        for (name, o, i) in layers {
            m.tensors
                .get(&format!("{name}.weight"))
                .context("missing planner tensor")?
                .check(&[o, i])?;
            m.tensors
                .get(&format!("{name}.bias"))
                .context("missing planner bias")?
                .check(&[o])?;
        }
        for (name, shape) in [
            ("token.weight", [33, 32]),
            ("position.weight", [4, 8]),
            ("depth.weight", [17, 8]),
            ("kind.weight", [3, 8]),
        ] {
            m.tensors
                .get(name)
                .context("missing planner embedding")?
                .check(&shape)?;
        }
        Ok(m)
    }
    pub(crate) fn matches(&self, logic: &str, graph: &str) -> bool {
        self.logic_sha256 == logic && self.graph_sha256 == graph
    }
    fn t(&self, n: &str) -> &Tensor {
        &self.tensors[n]
    }
    fn linear(&self, n: &str, x: &[f32]) -> V {
        let w = self.t(&format!("{n}.weight"));
        let b = self.t(&format!("{n}.bias"));
        b.values
            .iter()
            .enumerate()
            .map(|(i, b)| dot(w.row(i, x.len()), x) + b)
            .collect()
    }
    fn layer(&self, n: &str, x: &[f32]) -> V {
        self.linear(n, x).into_iter().map(f32::tanh).collect()
    }
    fn encode(&self, tokens: &[V], spans: &[V], pool: &[(usize, usize)]) -> Result<Encoding> {
        ensure!(
            !tokens.is_empty()
                && tokens.len() <= 256
                && tokens.iter().all(|x| x.len() == 142)
                && spans.len() == pool.len()
                && spans.len() <= 2048
                && !spans.is_empty()
                && spans.iter().all(|x| x.len() == 392)
                && pool.iter().all(|&(a, b)| a < b && b <= tokens.len()),
            "planner feature inventory"
        );
        let x: Rows = tokens.iter().map(|v| self.layer("text", v)).collect();
        let q: Rows = x.iter().map(|v| self.linear("tq", v)).collect();
        let k: Rows = x.iter().map(|v| self.linear("tk", v)).collect();
        let val: Rows = x.iter().map(|v| self.linear("tv", v)).collect();
        let text: Rows = x
            .iter()
            .zip(q)
            .map(|(row, query)| {
                let weights = probs(
                    k.iter()
                        .map(|key| dot(key, &query) / 32f32.sqrt())
                        .collect(),
                );
                let mut v = vec![0.; D];
                for (r, w) in val.iter().zip(weights) {
                    for (a, b) in v.iter_mut().zip(r) {
                        *a += w * b;
                    }
                }
                self.layer("context", &cat(&[row, &v]))
            })
            .collect();
        let spans: Rows = spans
            .iter()
            .zip(pool)
            .map(|(raw, &(a, b))| self.layer("span", &cat(&[raw, &mean(&text[a..b])])))
            .collect();
        let initial = self.layer("initial", &mean(&text));
        Ok(Encoding {
            text,
            spans,
            initial,
        })
    }
    fn initial(e: &Encoding) -> State {
        State {
            lp: 0.,
            program: vec![],
            frames: vec![Frame {
                kind: 0,
                quantified: 0,
                arity: 0,
                position: 0,
                depth: 0,
                parent: e.initial.clone(),
            }],
            history: e.initial.clone(),
            seen: [0; 2],
            arities: [0; 8],
        }
    }
    fn step(&self, e: &Encoding, f: &Frame, history: &[f32]) -> (V, V) {
        let q = self.layer(
            "query",
            &cat(&[
                &f.parent,
                history,
                self.t("position.weight").row(f.position, 8),
                self.t("depth.weight").row(f.depth.min(16), 8),
                self.t("kind.weight").row(f.kind, 8),
            ]),
        );
        let att = probs(e.text.iter().map(|x| dot(x, &q) / 8.).collect());
        let mut ctx = vec![0.; D];
        for (row, w) in e.text.iter().zip(att) {
            for (a, b) in ctx.iter_mut().zip(row) {
                *a += b * w;
            }
        }
        let h = self.layer("node", &cat(&[&q, &ctx]));
        (self.linear("op", &h), h)
    }
    fn advance(&self, state: &mut State, id: usize, h: &[f32], lp: f32) {
        let f = state.frames.pop().expect("frame available");
        let parent = self.layer("child", &cat(&[h, self.t("token.weight").row(id, 32)]));
        if let Some((kind, i)) = slot(id) {
            state.seen[kind] = state.seen[kind].max(i + 1);
            if kind == 0 {
                state.arities[i] = f.arity;
            }
        }
        state.history = self.layer("history", &cat(&[&state.history, &parent]));
        state
            .frames
            .extend(children(&f, id, &parent).into_iter().rev());
        state.program.push(id);
        state.lp += lp;
    }
    fn teacher(&self, e: &Encoding, program: &[usize]) -> Option<Formula> {
        let mut s = Self::initial(e);
        let mut slots: BTreeMap<usize, Rows> = BTreeMap::new();
        let mut nodes = Vec::new();
        for &id in program {
            let f = s.frames.last()?;
            let allowed = legal(f, &s);
            let j = allowed.iter().position(|&x| x == id)?;
            let (z, h) = self.step(e, f, &s.history);
            let lp = log_probs(&allowed.iter().map(|&x| z[x]).collect::<Vec<_>>())[j];
            if slot(id).is_some() {
                slots.entry(id).or_default().push(h.clone());
            }
            nodes.push(h.clone());
            self.advance(&mut s, id, &h, lp);
        }
        if !s.frames.is_empty() || slots.is_empty() {
            return None;
        }
        Some(Formula {
            lp: s.lp / program.len() as f32,
            slots,
            root: mean(&nodes),
        })
    }
    fn bind(&self, e: &Encoding, f: &Formula, program: &[usize]) -> Binding {
        let occurrence = self.schema == "ALR-NATIVE-TREE-PLAN-2";
        let mut positions = Vec::new();
        let mut atoms = Vec::new();
        let mut ids = Vec::new();
        let mut atom = 0;
        if occurrence {
            for (i, &id) in program.iter().enumerate() {
                if (11..=13).contains(&id) {
                    atom = i;
                }
                if slot(id).is_some() {
                    positions.push(i);
                    atoms.push(atom);
                    ids.push(id);
                }
            }
        } else {
            ids.extend(f.slots.keys().copied());
        }
        let mut counter = BTreeMap::<usize, usize>::new();
        let queries: Rows = ids
            .iter()
            .map(|&id| {
                let global = mean(&f.slots[&id]);
                let embedding = self.t("token.weight").row(id, 32);
                if occurrence {
                    let i = counter.entry(id).or_default();
                    let q = self.layer("occ_query", &cat(&[&f.slots[&id][*i], &global, embedding]));
                    *i += 1;
                    q
                } else {
                    self.layer("slot_query", &cat(&[&global, embedding]))
                }
            })
            .collect();
        let span_vectors = if occurrence {
            e.spans.iter().map(|x| self.layer("occ_span", x)).collect()
        } else {
            e.spans.clone()
        };
        let unary: Rows = queries
            .iter()
            .map(|q| span_vectors.iter().map(|s| dot(q, s) / 8.).collect())
            .collect();
        let left: Rows = span_vectors
            .iter()
            .map(|x| self.linear(if occurrence { "occ_left" } else { "left" }, x))
            .collect();
        let right: Rows = span_vectors
            .iter()
            .map(|x| self.linear(if occurrence { "occ_right" } else { "right" }, x))
            .collect();
        let gates: Vec<Rows> = queries
            .iter()
            .enumerate()
            .map(|(i, a)| {
                queries
                    .iter()
                    .enumerate()
                    .map(|(j, b)| {
                        if i == j {
                            vec![0.; R]
                        } else if occurrence {
                            let rel = [
                                u8::from(ids[i] == ids[j]) as f32,
                                u8::from(atoms[i] == atoms[j]) as f32,
                                u8::from(positions[i] < positions[j]) as f32,
                                u8::from(slot(ids[i]).map(|x| x.0) == slot(ids[j]).map(|x| x.0))
                                    as f32,
                            ];
                            self.layer("occ_gate", &cat(&[a, b, &rel]))
                        } else {
                            self.layer("gate", &cat(&[a, b]))
                        }
                    })
                    .collect()
            })
            .collect();
        let mut probability: Rows = unary.iter().cloned().map(probs).collect();
        let n = ids.len();
        let scale = 2. * (R as f32).sqrt() * (n.saturating_sub(1).max(1)) as f32;
        for _ in 0..2 {
            let expected = |features: &[V]| -> Rows {
                probability
                    .iter()
                    .map(|weights| {
                        let mut x = vec![0.; R];
                        for (v, w) in features.iter().zip(weights) {
                            for (a, b) in x.iter_mut().zip(v) {
                                *a += w * b;
                            }
                        }
                        x
                    })
                    .collect()
            };
            let el = expected(&left);
            let er = expected(&right);
            probability = (0..n)
                .map(|i| {
                    let mut gl = vec![0.; R];
                    let mut gr = vec![0.; R];
                    for j in 0..n {
                        for k in 0..R {
                            gl[k] += gates[i][j][k] * er[j][k];
                            gr[k] += gates[j][i][k] * el[j][k];
                        }
                    }
                    probs(
                        (0..e.spans.len())
                            .map(|k| {
                                unary[i][k] + (dot(&gl, &left[k]) + dot(&gr, &right[k])) / scale
                            })
                            .collect(),
                    )
                })
                .collect();
        }
        Binding {
            ids,
            positions,
            span_vectors,
            queries,
            unary,
            left,
            right,
            gates,
            probability,
        }
    }
    fn pair(b: &Binding, i: usize, j: usize, a: usize, c: usize) -> f32 {
        let mut v = 0.;
        for k in 0..R {
            v += b.left[a][k] * b.gates[i][j][k] * b.right[c][k]
                + b.left[c][k] * b.gates[j][i][k] * b.right[a][k];
        }
        v / (2. * (R as f32).sqrt() * b.ids.len().saturating_sub(1).max(1) as f32)
    }
    fn complete_score(&self, f: &Formula, b: &Binding, a: &[usize]) -> f32 {
        let n = a.len();
        let unary = (0..n).map(|i| b.unary[i][a[i]]).sum::<f32>() / n as f32;
        let mut pair = 0.;
        for i in 0..n {
            for j in 0..i {
                pair += Self::pair(b, i, j, a[i], a[j]);
            }
        }
        pair /= n as f32;
        let alignment = mean(
            &(0..n)
                .map(|i| {
                    self.layer(
                        if b.positions.is_empty() {
                            "align"
                        } else {
                            "occ_align"
                        },
                        &cat(&[&b.queries[i], &b.span_vectors[a[i]]]),
                    )
                })
                .collect::<Rows>(),
        );
        f.lp + unary
            + pair
            + self.linear(
                if b.positions.is_empty() {
                    "complete"
                } else {
                    "occ_final"
                },
                &cat(&[&f.root, &alignment]),
            )[0]
    }
    fn assignments(&self, f: &Formula, b: &Binding) -> Vec<(f32, Vec<usize>)> {
        let n = b.ids.len();
        let choices: Vec<_> = b.probability.iter().map(|z| top(z, 12)).collect();
        let compatible = |i: usize, j: usize| {
            b.ids[i] == b.ids[j] || slot(b.ids[i]).map(|s| s.0) != slot(b.ids[j]).map(|s| s.0)
        };
        let mut beam = vec![(0., Vec::<usize>::new())];
        for (i, candidates) in choices.iter().enumerate() {
            let mut next = Vec::new();
            for (score, a) in beam {
                for &v in candidates {
                    if a.iter()
                        .enumerate()
                        .any(|(j, &x)| x == v && !compatible(i, j))
                    {
                        continue;
                    }
                    let p = a
                        .iter()
                        .enumerate()
                        .map(|(j, &x)| Self::pair(b, i, j, v, x))
                        .sum::<f32>();
                    let mut assigned = a.clone();
                    assigned.push(v);
                    next.push((score + b.unary[i][v] + p, assigned));
                }
            }
            next.sort_by(|a, b| b.0.total_cmp(&a.0));
            next.truncate(8);
            beam = next;
        }
        let mut out = Vec::new();
        for (_, mut a) in beam.into_iter().take(4) {
            for _ in 0..2 {
                for i in 0..n {
                    let mut best = None;
                    for &v in &choices[i] {
                        if a.iter()
                            .enumerate()
                            .any(|(j, &x)| i != j && x == v && !compatible(i, j))
                        {
                            continue;
                        }
                        let score = b.unary[i][v]
                            + a.iter()
                                .enumerate()
                                .filter(|(j, _)| *j != i)
                                .map(|(j, &x)| Self::pair(b, i, j, v, x))
                                .sum::<f32>();
                        if best.is_none_or(|(s, j): (f32, usize)| score > s || score == s && v < j)
                        {
                            best = Some((score, v));
                        }
                    }
                    if let Some((_, v)) = best {
                        a[i] = v;
                    }
                }
            }
            out.push((self.complete_score(f, b, &a), a));
        }
        out
    }
    pub(crate) fn propose(
        &self,
        tokens: &[V],
        spans: &[V],
        pool: &[(usize, usize)],
    ) -> Result<Vec<PlannedFormula>> {
        let e = self.encode(tokens, spans, pool)?;
        let mut active = vec![Self::initial(&e)];
        let mut done = Vec::new();
        for _ in 0..64 {
            let mut next = Vec::new();
            for s in active {
                let f = s.frames.last().expect("incomplete formula");
                let allowed = legal(f, &s);
                if allowed.is_empty() {
                    continue;
                }
                let (z, h) = self.step(&e, f, &s.history);
                let log = log_probs(&allowed.iter().map(|&i| z[i]).collect::<Vec<_>>());
                for j in top(&log, 4) {
                    let mut c = s.clone();
                    self.advance(&mut c, allowed[j], &h, log[j]);
                    if c.frames.is_empty() {
                        done.push((c.lp / c.program.len() as f32, c.program));
                    } else {
                        next.push(c);
                    }
                }
            }
            next.sort_by(|a, b| b.lp.total_cmp(&a.lp));
            next.truncate(12);
            if next.is_empty() {
                break;
            }
            active = next;
        }
        done.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let mut out = Vec::new();
        for (_, program) in done.into_iter().take(12) {
            let Some(f) = self.teacher(&e, &program) else {
                continue;
            };
            if self.schema == "ALR-NATIVE-TREE-PLAN-2"
                && program.iter().filter(|&&id| slot(id).is_some()).count() > 32
            {
                continue;
            }
            let binding = self.bind(&e, &f, &program);
            for (score, assign) in self.assignments(&f, &binding) {
                let mut assignment = BTreeMap::new();
                for (&id, &span) in binding.ids.iter().zip(&assign) {
                    assignment.entry(id).or_insert(span);
                }
                out.push(PlannedFormula {
                    score,
                    program: program.clone(),
                    assignment,
                    occurrences: binding.positions.iter().copied().zip(assign).collect(),
                });
            }
        }
        ensure!(
            out.iter().all(|x| x.score.is_finite()),
            "nonfinite planner output"
        );
        out.sort_by(|a, b| b.score.total_cmp(&a.score));
        // Same abstract program with different source assignments is distinct;
        // exact duplicate assignments cannot count as independent hypotheses.
        let mut seen = BTreeSet::new();
        out.retain(|p| {
            seen.insert((
                p.program.clone(),
                p.assignment.clone(),
                p.occurrences.clone(),
            ))
        });
        out.truncate(6);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tree_child_roles_preserve_argument_order_and_scope() {
        let f = Frame {
            kind: 0,
            quantified: 1,
            arity: 0,
            position: 0,
            depth: 2,
            parent: vec![],
        };
        let a = children(&f, 13, &[]);
        assert_eq!(
            a.iter()
                .map(|x| (x.kind, x.position, x.arity, x.quantified))
                .collect::<Vec<_>>(),
            vec![(1, 0, 3, 1), (2, 1, 0, 1), (2, 2, 0, 1), (2, 3, 0, 1)]
        );
        assert_eq!(children(&f, 3, &[])[0].quantified, 2);
        assert_eq!(children(&f, 9, &[])[1].quantified, 1);
    }
}
