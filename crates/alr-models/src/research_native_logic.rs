//! Portable grammar-constrained whole-span proposition compiler.
//! The shared QA-SRL graph supplies contextual features and proposed roles;
//! learned span bindings remain hypotheses, not asserted semantic facts.
use crate::research_native_graph::{dot, softmax, NativeGraph, Tensor};
use crate::research_proposition_program::source_token_ranges;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const D: usize = 96;
pub(crate) const V: [&str; 33] = [
    "pad", "bos", "eos", "all", "some", "not", "and", "or", "xor", "imp", "iff", "a1", "a2", "a3",
    "v0", "v1", "v2", "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "k0", "k1", "k2", "k3", "k4",
    "k5", "k6", "k7",
];
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeLogicModel {
    schema: String,
    graph_sha256: String,
    tensors: BTreeMap<String, Tensor>,
    #[serde(skip)]
    artifact_sha256: String,
    #[serde(skip)]
    factored_search: bool,
    #[serde(skip)]
    tree_planner: Option<crate::research_native_tree_plan::NativeTreePlanner>,
    #[serde(skip)]
    document_tree: bool,
}
#[derive(Debug, Clone, Serialize)]
pub struct SpanBinding {
    pub token_range: [usize; 2],
    pub utf8_range: [usize; 2],
    pub surface: String,
    pub vector: Vec<f32>,
}
#[derive(Debug, Clone, Serialize)]
pub struct LogicProposal {
    pub score: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation_score: Option<f32>,
    pub program: Vec<String>,
    pub executable: Vec<String>,
    pub bindings: BTreeMap<String, SpanBinding>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub occurrences: BTreeMap<usize, SpanBinding>,
}
#[derive(Clone, Copy)]
enum Kind {
    Formula,
    Predicate(usize),
    Term,
}
#[derive(Clone)]
struct Beam {
    lp: f32,
    state: Vec<f32>,
    prev: usize,
    stack: Vec<(Kind, usize)>,
    seen: [usize; 2],
    predicate_arities: [usize; 8],
    program: Vec<usize>,
    bindings: BTreeMap<usize, (usize, Vec<f32>)>,
}
fn cat(xs: &[&[f32]]) -> Vec<f32> {
    xs.iter().flat_map(|x| x.iter().copied()).collect()
}
fn mean(xs: &[Vec<f32>], dim: usize) -> Vec<f32> {
    let mut out = vec![0.; dim];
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
fn sigmoid(x: f32) -> f32 {
    1. / (1. + (-x).exp())
}
fn normalized(x: Vec<f32>) -> Vec<f32> {
    let n = dot(&x, &x).sqrt().max(1e-12);
    x.into_iter().map(|v| v / n).collect()
}
fn log_probs(x: &[f32]) -> Vec<f32> {
    let m = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let s = x.iter().map(|v| (*v - m).exp()).sum::<f32>().ln() + m;
    x.iter().map(|v| *v - s).collect()
}
fn top(xs: &[f32], n: usize) -> Vec<usize> {
    let mut ids: Vec<_> = (0..xs.len()).collect();
    ids.sort_by(|&a, &b| xs[b].total_cmp(&xs[a]).then_with(|| a.cmp(&b)));
    ids.truncate(n);
    ids
}
fn slot(id: usize) -> Option<(usize, usize)> {
    match id {
        17..=24 => Some((0, id - 17)),
        25..=32 => Some((1, id - 25)),
        _ => None,
    }
}
/// Segmentation affects contextual encoding only. The entire document is
/// passed to the same formula planner; fragments are never asserted alone.
fn document_segments(text: &str, ranges: &[[usize; 2]]) -> Vec<(usize, usize)> {
    let mut start = 0;
    let mut segments = Vec::new();
    for i in 1..ranges.len() {
        let [a, b] = ranges[i - 1];
        if matches!(&text[a..b], "." | "!" | "?")
            && text[b..ranges[i][0]].chars().any(char::is_whitespace)
        {
            segments.push((start, i));
            start = i;
        }
    }
    if start < ranges.len() {
        segments.push((start, ranges.len()));
    }
    segments
}
fn allowed(b: &Beam) -> Vec<usize> {
    match b.stack.last() {
        None => vec![2],
        Some((Kind::Formula, d)) => {
            let mut a = vec![5, 6, 7, 8, 9, 10, 11, 12, 13];
            if *d < 3 {
                a.extend([3, 4]);
            }
            a
        }
        Some((Kind::Predicate(arity), _)) => (17..17 + (b.seen[0] + 1).min(8))
            .filter(|id| {
                matches!(b.predicate_arities[id - 17], 0) || b.predicate_arities[id - 17] == *arity
            })
            .collect(),
        Some((Kind::Term, d)) => (14..14 + *d)
            .chain(25..25 + (b.seen[1] + 1).min(8))
            .collect(),
    }
}
fn advance(b: &mut Beam, id: usize) {
    let (k, depth) = b.stack.pop().expect("legal token has frame");
    if let Some((r, i)) = slot(id) {
        b.seen[r] = b.seen[r].max(i + 1);
        if let Kind::Predicate(arity) = k {
            debug_assert!(
                r == 0 && (b.predicate_arities[i] == 0 || b.predicate_arities[i] == arity)
            );
            b.predicate_arities[i] = arity;
        }
    }
    if matches!(k, Kind::Formula) {
        match id {
            3 | 4 => b.stack.push((Kind::Formula, depth + 1)),
            5 => b.stack.push((Kind::Formula, depth)),
            6..=10 => b.stack.extend([(Kind::Formula, depth); 2]),
            11..=13 => {
                b.stack
                    .extend(std::iter::repeat_n((Kind::Term, depth), id - 10));
                b.stack.push((Kind::Predicate(id - 10), depth));
            }
            _ => unreachable!(),
        }
    }
    b.prev = id;
    b.program.push(id);
}
impl NativeLogicModel {
    pub fn load(bytes: &[u8], expected: &str, graph_sha: &str) -> Result<Self> {
        ensure!(
            bytes.len() <= 16 * 1024 * 1024 && hex::encode(Sha256::digest(bytes)) == expected,
            "logic model identity mismatch"
        );
        let mut m: Self = serde_json::from_slice(bytes)?;
        m.artifact_sha256 = expected.into();
        ensure!(
            m.schema == "ALR-NATIVE-LOGIC-1" && m.graph_sha256 == graph_sha,
            "logic graph identity mismatch"
        );
        let layers = [
            ("key", 96, 142),
            ("value", 96, 142),
            ("initial", 96, 142),
            ("span_key", 96, 392),
            ("query", 96, 96),
            ("fixed", 33, 192),
            ("anchor", 96, 192),
            ("slot", 64, 192),
            ("verifier", 1, 192),
            ("bind", 96, 192),
        ];
        ensure!(
            m.tensors.len() == 2 * layers.len() + 5,
            "unexpected logic tensors"
        );
        for (n, o, i) in layers {
            m.tensors
                .get(&format!("{n}.weight"))
                .context("missing logic weight")?
                .check(&[o, i])?;
            m.tensors
                .get(&format!("{n}.bias"))
                .context("missing logic bias")?
                .check(&[o])?;
        }
        for (n, shape) in [
            ("token.weight", vec![33, 48]),
            ("cell.weight_ih", vec![288, 144]),
            ("cell.weight_hh", vec![288, 96]),
            ("cell.bias_ih", vec![288]),
            ("cell.bias_hh", vec![288]),
        ] {
            m.tensors
                .get(n)
                .context("missing logic GRU tensor")?
                .check(&shape)?;
        }
        Ok(m)
    }
    pub(crate) fn artifact_sha256(&self) -> &str {
        &self.artifact_sha256
    }
    /// Research-only alternative search. Keep the frozen joint decoder available
    /// as a control; this changes no learned weights or proof authority.
    pub fn with_factored_search(mut self) -> Self {
        self.factored_search = true;
        self
    }
    pub fn with_tree_planner(
        mut self,
        planner: crate::research_native_tree_plan::NativeTreePlanner,
    ) -> Result<Self> {
        ensure!(
            planner.matches(&self.artifact_sha256, &self.graph_sha256),
            "planner requires original graph and compiler"
        );
        ensure!(!self.factored_search, "choose one structure search");
        self.tree_planner = Some(planner);
        Ok(self)
    }
    pub fn with_document_tree(mut self) -> Result<Self> {
        ensure!(
            self.tree_planner.is_some(),
            "document tree requires hierarchical planner"
        );
        self.document_tree = true;
        Ok(self)
    }
    pub(crate) fn document_tree_enabled(&self) -> bool {
        self.document_tree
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
    fn tanh_layer(&self, n: &str, x: &[f32]) -> Vec<f32> {
        self.linear(n, x).into_iter().map(f32::tanh).collect()
    }
    fn gru(&self, x: &[f32], state: &[f32]) -> Vec<f32> {
        let wi = self.t("cell.weight_ih");
        let wh = self.t("cell.weight_hh");
        let bi = self.t("cell.bias_ih");
        let bh = self.t("cell.bias_hh");
        (0..D)
            .map(|k| {
                let a = |g| dot(wi.row(g * D + k, x.len()), x) + bi.values[g * D + k];
                let b = |g| dot(wh.row(g * D + k, D), state) + bh.values[g * D + k];
                let r = sigmoid(a(0) + b(0));
                let z = sigmoid(a(1) + b(1));
                let n = (a(2) + r * b(2)).tanh();
                (1. - z) * n + z * state[k]
            })
            .collect()
    }
    fn step(
        &self,
        b: &Beam,
        k: &[Vec<f32>],
        v: &[Vec<f32>],
        spans: &[Vec<f32>],
    ) -> (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>, f32) {
        let q = self.linear("query", &b.state);
        let mut att: Vec<_> = k.iter().map(|x| dot(x, &q) / (D as f32).sqrt()).collect();
        softmax(&mut att);
        let mut ctx = vec![0.; D];
        for (x, a) in v.iter().zip(att) {
            for (y, z) in ctx.iter_mut().zip(x) {
                *y += a * z;
            }
        }
        let state = self.gru(
            &cat(&[self.t("token.weight").row(b.prev, 48), &ctx]),
            &b.state,
        );
        let f = cat(&[&state, &ctx]);
        let a = self.linear("anchor", &f);
        let ptr: Vec<_> = spans
            .iter()
            .map(|x| dot(x, &a) / (D as f32).sqrt())
            .collect();
        (
            self.linear("fixed", &f),
            state,
            normalized(self.linear("slot", &f)),
            ptr,
            self.linear("verifier", &f)[0],
        )
    }
    // Search the typed abstract formula independently of individual span
    // branches. A soft span expectation is used only for skeleton search;
    // executable proposals must subsequently bind every slot to a real span.
    fn skeletons(
        &self,
        initial: &Beam,
        k: &[Vec<f32>],
        v: &[Vec<f32>],
        sp: &[Vec<f32>],
    ) -> Vec<Vec<usize>> {
        let mut active = vec![initial.clone()];
        let mut complete = Vec::new();
        for _ in 0..65 {
            let mut next = Vec::new();
            for b in active {
                let (z, state, _, ptr, _) = self.step(&b, k, v, sp);
                let legal = allowed(&b);
                if legal.is_empty() {
                    continue;
                }
                let probs = log_probs(&legal.iter().map(|&i| z[i]).collect::<Vec<_>>());
                for j in top(&probs, 4) {
                    let id = legal[j];
                    let lp = b.lp + probs[j];
                    if id == 2 {
                        complete.push((lp / (b.program.len() + 1) as f32, b.program.clone()));
                        continue;
                    }
                    let mut c = b.clone();
                    c.lp = lp;
                    c.state = state.clone();
                    if slot(id).is_some_and(|(kind, index)| index >= b.seen[kind]) {
                        let mut w = ptr.clone();
                        softmax(&mut w);
                        let mut expected = vec![0.; D];
                        for (span, p) in sp.iter().zip(w) {
                            for (a, b) in expected.iter_mut().zip(span) {
                                *a += p * b;
                            }
                        }
                        c.state = self.tanh_layer("bind", &cat(&[&state, &expected]));
                    }
                    advance(&mut c, id);
                    next.push(c);
                }
            }
            next.sort_by(|a, b| b.lp.total_cmp(&a.lp));
            next.truncate(16);
            if next.is_empty() {
                break;
            }
            active = next;
        }
        complete.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        complete.dedup_by(|a, b| a.1 == b.1);
        complete.truncate(8);
        complete.into_iter().map(|(_, p)| p).collect()
    }

    fn bind_skeleton(
        &self,
        initial: &Beam,
        program: &[usize],
        k: &[Vec<f32>],
        v: &[Vec<f32>],
        sp: &[Vec<f32>],
    ) -> Vec<(Beam, f32)> {
        let mut active = vec![initial.clone()];
        for &id in program {
            let mut next = Vec::new();
            for b in active {
                let legal = allowed(&b);
                let Some(j) = legal.iter().position(|&x| x == id) else {
                    continue;
                };
                let (z, state, vector, ptr, _) = self.step(&b, k, v, sp);
                let lp = b.lp + log_probs(&legal.iter().map(|&i| z[i]).collect::<Vec<_>>())[j];
                if let Some((kind, _)) = slot(id).filter(|_| !b.bindings.contains_key(&id)) {
                    let scores = log_probs(&ptr);
                    let available: Vec<_> = top(&scores, scores.len())
                        .into_iter()
                        .filter(|i| {
                            !b.bindings.iter().any(|(&j, (p, _))| {
                                slot(j).is_some_and(|(r, _)| r == kind) && *p == *i
                            })
                        })
                        .take(4)
                        .collect();
                    for i in available {
                        let mut c = b.clone();
                        c.lp = lp + scores[i];
                        c.state = self.tanh_layer("bind", &cat(&[&state, &sp[i]]));
                        c.bindings.insert(id, (i, vector.clone()));
                        advance(&mut c, id);
                        next.push(c);
                    }
                } else {
                    let mut c = b;
                    c.lp = lp;
                    c.state = state;
                    advance(&mut c, id);
                    next.push(c);
                }
            }
            next.sort_by(|a, b| b.lp.total_cmp(&a.lp));
            next.truncate(4);
            if next.is_empty() {
                return vec![];
            }
            active = next;
        }
        active
            .into_iter()
            .filter(|b| b.stack.is_empty())
            .map(|b| {
                let (_, _, _, _, verifier) = self.step(&b, k, v, sp);
                let score = b.lp / (b.program.len() + 1) as f32 + verifier;
                (b, score)
            })
            .collect()
    }

    pub fn decode(&self, graph: &NativeGraph, text: &str) -> Result<Vec<LogicProposal>> {
        self.decode_with_verifier(graph, text, None)
    }
    pub fn decode_with_verifier(
        &self,
        graph: &NativeGraph,
        text: &str,
        whole_verifier: Option<&crate::research_native_logic_verifier::NativeLogicVerifier>,
    ) -> Result<Vec<LogicProposal>> {
        ensure!(
            graph.artifact_sha256 == self.graph_sha256,
            "wrong graph artifact"
        );
        ensure!(text.len() <= 16384, "text budget");
        let ranges = source_token_ranges(text);
        let tokens: Vec<_> = ranges.iter().map(|r| text[r[0]..r[1]].to_owned()).collect();
        ensure!(
            (1..=if self.document_tree { 256 } else { 64 }).contains(&tokens.len()),
            "logic window token budget"
        );
        let segments = if self.document_tree {
            document_segments(text, &ranges)
        } else {
            vec![(0, tokens.len())]
        };
        let graph = if self.document_tree {
            graph.analyze_document(&tokens, &segments, 0)?
        } else {
            graph.analyze_tokens(&tokens, 0)?
        };
        let h = &graph.contextual;
        let n = h.len();
        let boundary = |i: usize| {
            !tokens[i].is_empty() && tokens[i].chars().all(|c| c.is_alphanumeric() || c == '_')
        };
        let mut pool = BTreeSet::new();
        for &(start, end) in &segments {
            for a in start..end {
                for b in a + 1..=end.min(a + 8) {
                    if boundary(a) && boundary(b - 1) {
                        pool.insert((a, b));
                    }
                }
            }
        }
        let mut roles = vec![vec![0.; 14]; n];
        let mut span_roles: BTreeMap<(usize, usize), [f32; 7]> = BTreeMap::new();
        for e in &graph.edges {
            if boundary(e.start) && boundary(e.end - 1) {
                pool.insert((e.start, e.end));
            }
            roles[e.predicate][e.role] = 1.;
            for r in &mut roles[e.start..e.end] {
                r[7 + e.role] = 1.;
            }
            span_roles.entry((e.start, e.end)).or_insert([0.; 7])[e.role] = 1.;
        }
        let pool: Vec<_> = pool.into_iter().collect();
        ensure!(!pool.is_empty(), "no source spans");
        let tok: Vec<_> = h.iter().zip(&roles).map(|(x, r)| cat(&[x, r])).collect();
        let raw_spans: Vec<_> = pool
            .iter()
            .map(|&(a, b)| {
                let m = mean(&h[a..b], 128);
                let role = span_roles.get(&(a, b)).copied().unwrap_or([0.; 7]);
                cat(&[&h[a], &h[b - 1], &m, &role, &[(b - a) as f32 / 24.]])
            })
            .collect();
        let sp: Vec<_> = raw_spans
            .iter()
            .map(|v| self.tanh_layer("span_key", v))
            .collect();
        let whole_context = whole_verifier
            .map(|v| v.prepare(&self.artifact_sha256, &tok, &raw_spans))
            .transpose()?;
        let k: Vec<_> = tok.iter().map(|x| self.linear("key", x)).collect();
        let v: Vec<_> = tok.iter().map(|x| self.linear("value", x)).collect();
        let initial = Beam {
            lp: 0.,
            state: self.tanh_layer("initial", &mean(&tok, 142)),
            prev: 1,
            stack: vec![(Kind::Formula, 0)],
            seen: [0; 2],
            predicate_arities: [0; 8],
            program: vec![],
            bindings: BTreeMap::new(),
        };
        let mut active = vec![initial.clone()];
        let mut done = Vec::new();
        let materialize = |b: &Beam, score: f32| {
            let bindings: BTreeMap<_, _> = b
                .bindings
                .iter()
                .map(|(&slot, (i, v))| {
                    let (a, z) = pool[*i];
                    let range = [ranges[a][0], ranges[z - 1][1]];
                    (
                        V[slot].to_owned(),
                        SpanBinding {
                            token_range: [a, z],
                            utf8_range: range,
                            surface: text[range[0]..range[1]].to_owned(),
                            vector: v.clone(),
                        },
                    )
                })
                .collect();
            let program: Vec<_> = b.program.iter().map(|&i| V[i].to_owned()).collect();
            let executable = program
                .iter()
                .map(|t| {
                    bindings.get(t).map_or_else(
                        || t.clone(),
                        |a| format!("p{}-{}", a.token_range[0], a.token_range[1]),
                    )
                })
                .collect();
            LogicProposal {
                score,
                generation_score: None,
                program,
                executable,
                bindings,
                occurrences: BTreeMap::new(),
            }
        };
        if let Some(planner) = &self.tree_planner {
            // Reconstruct the original linker's slot representation using
            // the planner's exact proposed binding, not a second independent
            // pointer decision. The planner alone ranks the complete tree.
            let planned = planner.propose(&tok, &raw_spans, &pool)?;
            for p in planned {
                let mut b = initial.clone();
                let mut occurrences = BTreeMap::new();
                for (position, &id) in p.program.iter().enumerate() {
                    ensure!(allowed(&b).contains(&id), "planner grammar mismatch");
                    let (_, state, vector, _, _) = self.step(&b, &k, &v, &sp);
                    b.state = state;
                    if !p.occurrences.is_empty() && slot(id).is_some() {
                        let i = *p
                            .occurrences
                            .get(&position)
                            .context("missing occurrence pointer")?;
                        let &(a, z) = pool.get(i).context("occurrence span index")?;
                        let range = [ranges[a][0], ranges[z - 1][1]];
                        occurrences.insert(
                            position,
                            SpanBinding {
                                token_range: [a, z],
                                utf8_range: range,
                                surface: text[range[0]..range[1]].to_owned(),
                                vector: vector.clone(),
                            },
                        );
                    }
                    if slot(id).is_some() && !b.bindings.contains_key(&id) {
                        let i = *p.assignment.get(&id).context("missing planner binding")?;
                        ensure!(i < sp.len(), "planner span index");
                        b.state = self.tanh_layer("bind", &cat(&[&b.state, &sp[i]]));
                        b.bindings.insert(id, (i, vector));
                    }
                    advance(&mut b, id);
                }
                ensure!(
                    b.stack.is_empty() && b.bindings.len() == p.assignment.len(),
                    "incomplete planner tree"
                );
                ensure!(
                    occurrences.len() == p.occurrences.len(),
                    "incomplete occurrence inventory"
                );
                let mut proposal = materialize(&b, p.score);
                for (&i, span) in &occurrences {
                    proposal.executable[i] =
                        format!("p{}-{}", span.token_range[0], span.token_range[1]);
                }
                proposal.occurrences = occurrences;
                done.push(proposal);
            }
            return Ok(done);
        }
        for _ in 0..65 {
            let mut next = Vec::new();
            for b in active {
                let (z, state, vector, ptr, verifier) = self.step(&b, &k, &v, &sp);
                let legal = allowed(&b);
                if legal.is_empty() {
                    continue;
                }
                let probs = log_probs(&legal.iter().map(|&i| z[i]).collect::<Vec<_>>());
                for j in top(&probs, 3) {
                    let id = legal[j];
                    let lp = b.lp + probs[j];
                    if id == 2 {
                        done.push(materialize(
                            &b,
                            lp / (b.program.len() + 1) as f32 + verifier,
                        ));
                        continue;
                    }
                    if let Some((kind, _)) = slot(id).filter(|_| !b.bindings.contains_key(&id)) {
                        let scores = log_probs(&ptr);
                        for i in top(&scores, 4) {
                            if b.bindings.iter().any(|(&j, (p, _))| {
                                slot(j).is_some_and(|(r, _)| r == kind) && *p == i
                            }) {
                                continue;
                            }
                            let mut c = b.clone();
                            c.lp = lp + scores[i];
                            c.state = self.tanh_layer("bind", &cat(&[&state, &sp[i]]));
                            c.bindings.insert(id, (i, vector.clone()));
                            advance(&mut c, id);
                            next.push(c);
                        }
                    } else {
                        let mut c = b.clone();
                        c.lp = lp;
                        c.state = state.clone();
                        advance(&mut c, id);
                        next.push(c);
                    }
                }
            }
            next.sort_by(|a, b| b.lp.total_cmp(&a.lp));
            next.truncate(6);
            if next.is_empty() {
                break;
            }
            active = next;
        }
        if self.factored_search {
            ensure!(
                whole_verifier.is_some(),
                "factored search requires complete verifier"
            );
            for program in self.skeletons(&initial, &k, &v, &sp) {
                for (b, score) in self.bind_skeleton(&initial, &program, &k, &v, &sp) {
                    done.push(materialize(&b, score));
                }
            }
            // Duplicate executable programs cannot manufacture consensus.
            done.sort_by(|a, b| {
                a.executable
                    .cmp(&b.executable)
                    .then_with(|| b.score.total_cmp(&a.score))
            });
            done.dedup_by(|a, b| a.executable == b.executable);
        }
        if let (Some(v), Some(context)) = (whole_verifier, whole_context.as_ref()) {
            for proposal in &mut done {
                proposal.generation_score = Some(proposal.score);
                proposal.score = v.score(context, proposal, &pool)?;
            }
        }
        done.sort_by(|a, b| b.score.total_cmp(&a.score));
        done.truncate(6);
        ensure!(
            done.iter()
                .all(|p| p.score.is_finite() && p.program.len() <= 64),
            "invalid logic proposal"
        );
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn document_encoding_segments_keep_all_original_tokens() {
        let text = "Érica has 1.5 litres. João has 2 litres? Next record.";
        let ranges = source_token_ranges(text);
        let segments = document_segments(text, &ranges);
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].0, 0);
        assert_eq!(segments.last().unwrap().1, ranges.len());
        assert!(segments.windows(2).all(|w| w[0].1 == w[1].0));
    }
    #[test]
    fn reused_predicate_slots_keep_their_declared_arity() {
        let mut b = Beam {
            lp: 0.,
            state: vec![],
            prev: 1,
            stack: vec![(Kind::Formula, 0)],
            seen: [0; 2],
            predicate_arities: [0; 8],
            program: vec![],
            bindings: BTreeMap::new(),
        };
        // and (a1 s0 k0) (a2 s1 k0 k1)
        for id in [6, 11, 17, 25, 12] {
            assert!(allowed(&b).contains(&id));
            advance(&mut b, id);
        }
        assert!(!allowed(&b).contains(&17));
        assert!(allowed(&b).contains(&18));
        for id in [18, 25, 26] {
            assert!(allowed(&b).contains(&id));
            advance(&mut b, id);
        }
        assert_eq!(allowed(&b), [2]);
        assert_eq!(&b.predicate_arities[..2], &[1, 2]);
    }
}
