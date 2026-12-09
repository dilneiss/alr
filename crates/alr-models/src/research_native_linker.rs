//! Conditional whole-span identity proposals. A link is not semantic truth.
//! Complete-link clustering cannot merge two distinct symbols from the same
//! program, or predicates of different arity, via transitive similarity.
use crate::research_native_graph::{dot, Tensor};
use crate::research_native_logic::{LogicProposal, NativeLogicModel, SpanBinding};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeSymbolLinker {
    schema: String,
    logic_sha256: String,
    tensors: BTreeMap<String, Tensor>,
}
#[derive(Debug, Serialize)]
pub struct LinkedSpan {
    pub program_index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program_token: Option<usize>,
    pub slot: String,
    pub arity: usize,
    pub identity: usize,
    pub utf8_range: [usize; 2],
}
#[derive(Debug, Serialize)]
pub struct LinkedPrograms {
    pub programs: Vec<Vec<String>>,
    pub bindings: Vec<LinkedSpan>,
}
struct Slot<'a> {
    program: usize,
    name: &'a str,
    arity: usize,
    span: &'a SpanBinding,
    occurrences: Vec<(usize, &'a SpanBinding)>,
}
fn arities(p: &LogicProposal) -> Result<BTreeMap<&str, usize>> {
    let mut out = BTreeMap::new();
    for (i, t) in p.program.iter().enumerate() {
        match t.as_str() {
            "a1" | "a2" | "a3" => {
                let name = p
                    .program
                    .get(i + 1)
                    .context("missing predicate slot")?
                    .as_str();
                let n = t[1..].parse::<usize>()?;
                ensure!(name.starts_with('s'), "predicate slot kind");
                ensure!(
                    out.insert(name, n).is_none_or(|old| old == n),
                    "mixed predicate arity"
                );
            }
            _ if t.starts_with('k') => {
                out.insert(t.as_str(), 0);
            }
            _ => {}
        }
    }
    ensure!(
        out.len() == p.bindings.len() && out.keys().all(|k| p.bindings.contains_key(*k)),
        "slot inventory mismatch"
    );
    Ok(out)
}
fn gelu(x: f32) -> f32 {
    // Numerical Recipes erf approximation; no runtime math dependency.
    let z = x / std::f32::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.3275911 * z.abs());
    let erf = 1.0
        - (((((1.0614054 * t - 1.4531521) * t) + 1.4214138) * t - 0.28449672) * t + 0.2548296)
            * t
            * (-z * z).exp();
    x * 0.5 * (1. + erf.copysign(z))
}
fn surface_key(s: &str) -> String {
    crate::research_proposition_program::source_token_ranges(s)
        .iter()
        .map(|[a, b]| s[*a..*b].to_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}
impl NativeSymbolLinker {
    pub fn load(bytes: &[u8], expected: &str, logic_sha: &str) -> Result<Self> {
        ensure!(
            bytes.len() <= 4 * 1024 * 1024 && hex::encode(Sha256::digest(bytes)) == expected,
            "linker identity mismatch"
        );
        let m: Self = serde_json::from_slice(bytes)?;
        ensure!(
            m.schema == "ALR-NATIVE-LINK-1" && m.logic_sha256 == logic_sha,
            "linker logic mismatch"
        );
        ensure!(m.tensors.len() == 6, "linker tensor count");
        for (n, o, i) in [(0, 96, 131), (2, 32, 96), (4, 2, 32)] {
            m.tensors
                .get(&format!("network.{n}.weight"))
                .context("missing link weight")?
                .check(&[o, i])?;
            m.tensors
                .get(&format!("network.{n}.bias"))
                .context("missing link bias")?
                .check(&[o])?;
        }
        Ok(m)
    }
    fn linear(&self, n: usize, x: &[f32]) -> Vec<f32> {
        let w = &self.tensors[&format!("network.{n}.weight")];
        let b = &self.tensors[&format!("network.{n}.bias")];
        b.values
            .iter()
            .enumerate()
            .map(|(i, b)| dot(w.row(i, x.len()), x) + b)
            .collect()
    }
    fn margin(&self, a: &SpanBinding, b: &SpanBinding, predicate: bool) -> Result<f32> {
        let x = &a.vector;
        let y = &b.vector;
        ensure!(
            x.len() == 64 && y.len() == 64 && x.iter().chain(y).all(|v| v.is_finite()),
            "link feature bounds"
        );
        let mut f: Vec<_> = x.iter().zip(y).map(|(u, v)| (u - v).abs()).collect();
        f.extend(x.iter().zip(y).map(|(u, v)| u * v));
        f.push(dot(x, y));
        f.push(if surface_key(&a.surface) == surface_key(&b.surface) {
            1.
        } else {
            0.
        });
        f.push(if predicate { 1. } else { 0. });
        let h: Vec<_> = self.linear(0, &f).into_iter().map(gelu).collect();
        let h: Vec<_> = self.linear(2, &h).into_iter().map(gelu).collect();
        let z = self.linear(4, &h);
        let m = z[1] - z[0];
        ensure!(m.is_finite(), "nonfinite link");
        Ok(m)
    }
    pub fn link(
        &self,
        logic: &NativeLogicModel,
        proposals: &[&LogicProposal],
    ) -> Result<LinkedPrograms> {
        ensure!(
            logic.artifact_sha256() == self.logic_sha256,
            "linker requires frozen logic artifact"
        );
        let mut slots = Vec::new();
        for (i, p) in proposals.iter().enumerate() {
            ensure!(
                p.occurrences.is_empty()
                    || p.occurrences.len()
                        == p.program
                            .iter()
                            .filter(|t| p.bindings.contains_key(*t))
                            .count(),
                "incomplete occurrence link inventory"
            );
            ensure!(
                p.occurrences.iter().all(|(j, _)| p
                    .program
                    .get(*j)
                    .is_some_and(|t| p.bindings.contains_key(t))),
                "non-slot occurrence link"
            );
            for (name, arity) in arities(p)? {
                let occurrences = p
                    .occurrences
                    .iter()
                    .filter_map(|(&j, s)| (p.program[j] == name).then_some((j, s)))
                    .collect();
                slots.push(Slot {
                    program: i,
                    name,
                    arity,
                    span: &p.bindings[name],
                    occurrences,
                });
            }
        }
        ensure!(slots.len() <= 512, "global symbol budget");
        let n = slots.len();
        let mut edge = vec![vec![false; n]; n];
        let mut candidates = Vec::new();
        for i in 0..n {
            for j in i + 1..n {
                let a = &slots[i];
                let b = &slots[j];
                if a.program == b.program || a.arity != b.arity {
                    continue;
                }
                // All occurrences must support a proposed inter-program
                // identity. A single high-similarity mention cannot merge
                // incompatible participants through transitive clustering.
                let ax: Vec<_> = if a.occurrences.is_empty() {
                    vec![a.span]
                } else {
                    a.occurrences.iter().map(|(_, s)| *s).collect()
                };
                let bx: Vec<_> = if b.occurrences.is_empty() {
                    vec![b.span]
                } else {
                    b.occurrences.iter().map(|(_, s)| *s).collect()
                };
                let mut m = f32::INFINITY;
                for x in ax {
                    for y in &bx {
                        m = m.min(self.margin(x, y, a.arity > 0)?);
                    }
                }
                if m > 0. {
                    edge[i][j] = true;
                    edge[j][i] = true;
                    candidates.push((m, i, j));
                }
            }
        }
        candidates.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| (a.1, a.2).cmp(&(b.1, b.2)))
        });
        let mut owner: Vec<_> = (0..n).collect();
        let mut groups: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
        for (_, i, j) in candidates {
            let a = owner[i];
            let b = owner[j];
            if a == b
                || !groups[a]
                    .iter()
                    .all(|&x| groups[b].iter().all(|&y| edge[x][y]))
            {
                continue;
            }
            let moved = std::mem::take(&mut groups[b]);
            for &x in &moved {
                owner[x] = a;
            }
            groups[a].extend(moved);
        }
        let mut map = BTreeMap::new();
        let mut occurrence_map = BTreeMap::new();
        let mut bindings = Vec::new();
        for (i, s) in slots.iter().enumerate() {
            let [a, b] = s.span.token_range;
            map.insert((s.program, s.name), format!("l{}:p{a}-{b}", owner[i]));
            if s.occurrences.is_empty() {
                bindings.push(LinkedSpan {
                    program_index: s.program,
                    program_token: None,
                    slot: s.name.into(),
                    arity: s.arity,
                    identity: owner[i],
                    utf8_range: s.span.utf8_range,
                });
            } else {
                for &(position, span) in &s.occurrences {
                    let [a, b] = span.token_range;
                    occurrence_map.insert((s.program, position), format!("l{}:p{a}-{b}", owner[i]));
                    bindings.push(LinkedSpan {
                        program_index: s.program,
                        program_token: Some(position),
                        slot: s.name.into(),
                        arity: s.arity,
                        identity: owner[i],
                        utf8_range: span.utf8_range,
                    });
                }
            }
        }
        let programs = proposals
            .iter()
            .enumerate()
            .map(|(i, p)| {
                p.program
                    .iter()
                    .enumerate()
                    .map(|(position, t)| {
                        occurrence_map
                            .get(&(i, position))
                            .or_else(|| map.get(&(i, t.as_str())))
                            .cloned()
                            .unwrap_or_else(|| t.clone())
                    })
                    .collect()
            })
            .collect();
        Ok(LinkedPrograms { programs, bindings })
    }
}
