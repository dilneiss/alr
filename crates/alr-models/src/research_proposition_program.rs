//! Bounded research-only execution of learned logical programs.
//! A source-bound program remains a hypothesis about language. SAT replay
//! certifies logical consequence conditional on that program, not its
//! semantic equivalence to the original sentence. Never authorize actions.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const MAX_RECORDS: usize = 16;
const MAX_PROGRAM: usize = 64;
const MAX_DOMAIN: usize = 12;
const MAX_VARS: usize = 512;
const MAX_CLAUSES: usize = 4096;
const MAX_GROUND: usize = 2048;
const MAX_WORK: usize = 2_000_000;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceProgram {
    pub id: String,
    pub text: String,
    pub sha256: String,
    pub program: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProgramCase {
    pub premises: Vec<SourceProgram>,
    pub claims: Vec<SourceProgram>,
    // "source" permits only actual token pointers. "annotation_oracle"
    // accepts named symbols from independently annotated gold formulae.
    // "linked_source" binds a proposed global identity to a local token.
    pub mode: String,
    pub primitive: String,
    #[serde(default)]
    pub score_anchors: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LogicalState {
    True,
    False,
    Unknown,
    Inconsistent,
    Unsupported,
    BudgetExhausted,
}

#[derive(Debug, Serialize)]
pub struct SourceTrace {
    pub id: String,
    pub sha256: String,
    pub decisive: bool,
    pub conflict_premise: bool,
    pub program_sha256: String,
    pub source_bindings: Vec<SourceBinding>,
}

#[derive(Debug, Serialize)]
pub struct SourceBinding {
    pub program_token: usize,
    pub identity: String,
    pub utf8_range: [usize; 2],
}

#[derive(Debug, Serialize)]
pub struct ProgramOutcome {
    pub states: Vec<LogicalState>,
    pub selected_option: Option<usize>,
    pub ordinal_score: Option<f64>,
    pub traces: Vec<Vec<SourceTrace>>,
    pub claim_traces: Vec<SourceTrace>,
    pub semantic_verified: bool,
    pub action_authorized: bool,
    pub status: &'static str,
}

#[derive(Debug, Clone)]
enum Term {
    Var(usize),
    Constant(String),
}

#[derive(Debug, Clone)]
enum Formula {
    Atom(String, Vec<Term>),
    Not(Box<Self>),
    Binary(Binary, Box<Self>, Box<Self>),
    Quant(bool, Box<Self>), // true = universal
}

#[derive(Debug, Clone, Copy)]
enum Binary {
    And,
    Or,
    Xor,
    Imp,
    Iff,
}

fn digest(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

/// Same token convention as the training artifact for ASCII/Latin words.
/// Every pointer is resolved against a complete original token, never a
/// caller-supplied shortened substring.
fn tokens(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in s.char_indices() {
        if c.is_alphanumeric() || c == '_' {
            start.get_or_insert(i);
        } else {
            if let Some(a) = start.take() {
                out.push(&s[a..i]);
            }
            if !c.is_whitespace() {
                out.push(&s[i..i + c.len_utf8()]);
            }
        }
    }
    if let Some(a) = start {
        out.push(&s[a..]);
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SymbolMode {
    Source,
    Linked,
    Document,
    DocumentLinked,
    Oracle,
}
impl SymbolMode {
    fn linked(self) -> bool {
        matches!(self, Self::Linked | Self::DocumentLinked)
    }
    fn token_limit(self) -> usize {
        if matches!(self, Self::Document | Self::DocumentLinked) {
            256
        } else {
            64
        }
    }
}

fn pointer_token(t: &str, mode: SymbolMode) -> Result<(Option<&str>, std::ops::Range<usize>)> {
    let (identity, pointer) = if mode.linked() {
        let (id, p) = t.split_once(':').context("missing linked source pointer")?;
        let n = id
            .strip_prefix('l')
            .context("invalid link identity")?
            .parse::<usize>()?;
        ensure!(n < 1024 && id == format!("l{n}"), "invalid link identity");
        (Some(id), p)
    } else {
        (None, t)
    };
    let raw = pointer
        .strip_prefix('p')
        .context("expected source pointer")?;
    let (start, end) = match raw.split_once('-') {
        Some((a, b)) => (a.parse::<usize>()?, b.parse::<usize>()?),
        None => {
            let a = raw.parse::<usize>()?;
            (a, a.checked_add(1).context("pointer overflow")?)
        }
    };
    ensure!(
        start < end && end <= mode.token_limit() && end - start <= 24,
        "invalid span pointer"
    );
    Ok((identity, start..end))
}

fn symbol(t: &str, source: &[&str], mode: SymbolMode) -> Result<String> {
    if mode == SymbolMode::Oracle {
        let name = t.strip_prefix("n:").context("expected annotated symbol")?;
        ensure!(
            !name.is_empty()
                && name.len() <= 128
                && name.chars().all(|c| c.is_alphanumeric() || c == '_'),
            "invalid annotated symbol"
        );
        return Ok(name.to_owned());
    }
    let (identity, range) = pointer_token(t, mode)?;
    let span = source.get(range).context("pointer outside source")?;
    ensure!(
        span.first()
            .is_some_and(|w| w.chars().all(|c| c.is_alphanumeric() || c == '_'))
            && span
                .last()
                .is_some_and(|w| w.chars().all(|c| c.is_alphanumeric() || c == '_')),
        "invalid span boundaries"
    );
    Ok(identity.map(str::to_owned).unwrap_or_else(|| {
        span.iter()
            .map(|word| word.to_lowercase())
            .collect::<Vec<_>>()
            .join(" ")
    }))
}

fn parse(source: &SourceProgram, mode: SymbolMode) -> Result<Formula> {
    ensure!(
        !source.id.is_empty()
            && source.id.len() <= 128
            && !source.text.trim().is_empty()
            && source.text.len() <= 16 * 1024
            && digest(&source.text) == source.sha256
            && !source.program.is_empty()
            && source.program.len() <= MAX_PROGRAM,
        "invalid source"
    );
    let words = tokens(&source.text);
    ensure!(
        mode == SymbolMode::Oracle || words.len() <= mode.token_limit(),
        "source token budget"
    );
    fn read(
        p: &[String],
        i: &mut usize,
        words: &[&str],
        mode: SymbolMode,
        vars: usize,
        depth: usize,
    ) -> Result<Formula> {
        ensure!(depth <= 16, "formula depth");
        let op = p.get(*i).context("missing opcode")?.as_str();
        *i += 1;
        match op {
            "a1" | "a2" | "a3" => {
                let n = op[1..].parse::<usize>()?;
                let pred = symbol(p.get(*i).context("missing predicate")?, words, mode)?;
                *i += 1;
                let mut args = Vec::with_capacity(n);
                for _ in 0..n {
                    let t = p.get(*i).context("missing term")?;
                    *i += 1;
                    if let Some(v) = t.strip_prefix('v') {
                        let v = v.parse::<usize>()?;
                        ensure!(v < vars, "unbound variable");
                        args.push(Term::Var(v));
                    } else {
                        args.push(Term::Constant(symbol(t, words, mode)?));
                    }
                }
                Ok(Formula::Atom(pred, args))
            }
            "all" | "some" => {
                ensure!(vars < 3, "too many variables");
                Ok(Formula::Quant(
                    op == "all",
                    Box::new(read(p, i, words, mode, vars + 1, depth + 1)?),
                ))
            }
            "not" => Ok(Formula::Not(Box::new(read(
                p,
                i,
                words,
                mode,
                vars,
                depth + 1,
            )?))),
            "and" | "or" | "xor" | "imp" | "iff" => {
                let b = match op {
                    "and" => Binary::And,
                    "or" => Binary::Or,
                    "xor" => Binary::Xor,
                    "imp" => Binary::Imp,
                    _ => Binary::Iff,
                };
                Ok(Formula::Binary(
                    b,
                    Box::new(read(p, i, words, mode, vars, depth + 1)?),
                    Box::new(read(p, i, words, mode, vars, depth + 1)?),
                ))
            }
            _ => anyhow::bail!("unknown opcode"),
        }
    }
    let mut i = 0;
    let result = read(&source.program, &mut i, &words, mode, 0, 0)?;
    ensure!(i == source.program.len(), "trailing opcode");
    Ok(result)
}

/// Function-free, equality-free, existential-then-universal prefix fragment.
/// The domain of all named constants and independent existential witnesses,
/// plus a default element, suffices for satisfiability in this fragment.
/// Universal-before-existential is not approximated by a fixed witness.
fn prefix(f: &Formula, mut negated: bool) -> Result<(Vec<bool>, Formula)> {
    let mut qs = Vec::new();
    let mut node = f;
    loop {
        match node {
            Formula::Not(a) => {
                negated = !negated;
                node = a;
            }
            Formula::Quant(all, a) => {
                qs.push(*all ^ negated);
                node = a;
            }
            _ => break,
        }
    }
    let mut seen_universal = false;
    for &all in &qs {
        if all {
            seen_universal = true;
        } else {
            ensure!(!seen_universal, "unsupported dependent existential");
        }
    }
    fn matrix(f: &Formula) -> bool {
        match f {
            Formula::Quant(_, _) => false,
            Formula::Atom(_, _) => true,
            Formula::Not(a) => matrix(a),
            Formula::Binary(_, a, b) => matrix(a) && matrix(b),
        }
    }
    ensure!(matrix(node), "non-prefix quantifier");
    Ok((
        qs,
        if negated {
            Formula::Not(Box::new(node.clone()))
        } else {
            node.clone()
        },
    ))
}

fn signature(
    f: &Formula,
    constants: &mut BTreeSet<String>,
    arities: &mut BTreeMap<String, usize>,
) -> Result<()> {
    match f {
        Formula::Atom(p, terms) => {
            ensure!(
                arities
                    .insert(p.clone(), terms.len())
                    .is_none_or(|a| a == terms.len()),
                "mixed predicate arity"
            );
            for t in terms {
                if let Term::Constant(c) = t {
                    constants.insert(c.clone());
                }
            }
        }
        Formula::Not(a) | Formula::Quant(_, a) => signature(a, constants, arities)?,
        Formula::Binary(_, a, b) => {
            signature(a, constants, arities)?;
            signature(b, constants, arities)?;
        }
    }
    Ok(())
}

#[derive(Default)]
struct Cnf {
    atoms: BTreeMap<(String, Vec<usize>), i32>,
    vars: usize,
    clauses: Vec<Vec<i32>>,
    grounded: usize,
}

impl Cnf {
    fn var(&mut self) -> Result<i32> {
        ensure!(self.vars < MAX_VARS, "budget: variables");
        self.vars += 1;
        Ok(self.vars as i32)
    }
    fn clause(&mut self, c: &[i32]) -> Result<()> {
        ensure!(self.clauses.len() < MAX_CLAUSES, "budget: clauses");
        self.clauses.push(c.to_vec());
        Ok(())
    }
    fn matrix(
        &mut self,
        f: &Formula,
        env: &[usize],
        constants: &BTreeMap<String, usize>,
    ) -> Result<i32> {
        match f {
            Formula::Atom(p, terms) => {
                let args = terms
                    .iter()
                    .map(|t| match t {
                        Term::Var(i) => env.get(*i).copied().context("variable outside scope"),
                        Term::Constant(c) => constants.get(c).copied().context("missing constant"),
                    })
                    .collect::<Result<Vec<_>>>()?;
                let k = (p.clone(), args);
                if let Some(&v) = self.atoms.get(&k) {
                    return Ok(v);
                }
                let v = self.var()?;
                self.atoms.insert(k, v);
                Ok(v)
            }
            Formula::Not(a) => Ok(-self.matrix(a, env, constants)?),
            Formula::Binary(op, a, b) => {
                let x = self.matrix(a, env, constants)?;
                let y = self.matrix(b, env, constants)?;
                let z = self.var()?;
                // Truth-table Tseitin equivalence, including exclusive-or.
                for xv in [false, true] {
                    for yv in [false, true] {
                        let v = match op {
                            Binary::And => xv && yv,
                            Binary::Or => xv || yv,
                            Binary::Xor => xv ^ yv,
                            Binary::Imp => !xv || yv,
                            Binary::Iff => xv == yv,
                        };
                        self.clause(&[
                            if xv { -x } else { x },
                            if yv { -y } else { y },
                            if v { z } else { -z },
                        ])?;
                    }
                }
                Ok(z)
            }
            Formula::Quant(_, _) => anyhow::bail!("unsupported nested quantifier"),
        }
    }
    fn ground(
        &mut self,
        f: &Formula,
        qs: &[bool],
        witnesses: &[usize],
        domain: usize,
        env: &mut Vec<usize>,
        constants: &BTreeMap<String, usize>,
    ) -> Result<()> {
        if env.len() == qs.len() {
            ensure!(self.grounded < MAX_GROUND, "budget: ground instances");
            self.grounded += 1;
            let v = self.matrix(f, env, constants)?;
            return self.clause(&[v]);
        }
        let i = env.len();
        if qs[i] {
            for v in 0..domain {
                env.push(v);
                self.ground(f, qs, witnesses, domain, env, constants)?;
                env.pop();
            }
        } else {
            env.push(witnesses[i]);
            self.ground(f, qs, witnesses, domain, env, constants)?;
            env.pop();
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sat {
    Yes,
    No,
    Budget,
    Unsupported,
}

fn dpll(clauses: &[Vec<i32>], mut values: Vec<i8>, work: &mut usize) -> Sat {
    let mut changed = true;
    while changed {
        changed = false;
        for c in clauses {
            if *work < c.len() + 1 {
                return Sat::Budget;
            }
            *work -= c.len() + 1;
            let mut satisfied = false;
            let mut free = 0;
            let mut last = 0;
            for &l in c {
                let v = values[l.unsigned_abs() as usize];
                if v != 0 && (v > 0) == (l > 0) {
                    satisfied = true;
                    break;
                }
                if v == 0 {
                    free += 1;
                    last = l;
                }
            }
            if satisfied {
                continue;
            }
            if free == 0 {
                return Sat::No;
            }
            if free == 1 {
                values[last.unsigned_abs() as usize] = if last > 0 { 1 } else { -1 };
                changed = true;
            }
        }
    }
    // Select an unassigned variable in a not-yet-satisfied clause.
    let mut branch = None;
    for c in clauses {
        if *work < c.len() + 1 {
            return Sat::Budget;
        }
        *work -= c.len() + 1;
        if c.iter().any(|&l| {
            let v = values[l.unsigned_abs() as usize];
            v != 0 && (v > 0) == (l > 0)
        }) {
            continue;
        }
        branch = c
            .iter()
            .find(|l| values[l.unsigned_abs() as usize] == 0)
            .map(|l| l.unsigned_abs() as usize);
        if branch.is_some() {
            break;
        }
    }
    let Some(v) = branch else {
        return Sat::Yes;
    };
    let mut other = values.clone();
    values[v] = 1;
    other[v] = -1;
    let a = dpll(clauses, values, work);
    if a == Sat::Yes {
        return a;
    }
    let b = dpll(clauses, other, work);
    if b == Sat::Yes {
        return b;
    }
    if a == Sat::No && b == Sat::No {
        Sat::No
    } else {
        Sat::Budget
    }
}

fn sat_inner(formulas: &[(&Formula, bool)]) -> Result<Sat> {
    let mut constants = BTreeSet::new();
    let mut arities = BTreeMap::new();
    let mut compiled = Vec::new();
    for (f, neg) in formulas {
        signature(f, &mut constants, &mut arities)?;
        compiled.push(prefix(f, *neg)?);
    }
    let names: BTreeMap<_, _> = constants
        .into_iter()
        .enumerate()
        .map(|(i, c)| (c, i))
        .collect();
    let mut domain = names.len().max(1);
    let mut witness_lists = Vec::new();
    for (qs, _) in &compiled {
        let mut witnesses = vec![0; qs.len()];
        for (i, &all) in qs.iter().enumerate() {
            if !all {
                witnesses[i] = domain;
                domain += 1;
            }
        }
        witness_lists.push(witnesses);
    }
    ensure!(domain <= MAX_DOMAIN, "budget: domain");
    let mut cnf = Cnf::default();
    for ((qs, f), witnesses) in compiled.iter().zip(witness_lists) {
        cnf.ground(f, qs, &witnesses, domain, &mut Vec::new(), &names)?;
    }
    let mut work = MAX_WORK;
    Ok(dpll(&cnf.clauses, vec![0; cnf.vars + 1], &mut work))
}
fn sat(formulas: &[(&Formula, bool)]) -> Sat {
    match sat_inner(formulas) {
        Ok(v) => v,
        Err(e) if e.to_string().starts_with("budget:") => Sat::Budget,
        Err(_) => Sat::Unsupported,
    }
}
fn judge(premises: &[&Formula], claim: &Formula) -> LogicalState {
    let mut fs: Vec<_> = premises.iter().map(|&f| (f, false)).collect();
    match sat(&fs) {
        Sat::No => return LogicalState::Inconsistent,
        Sat::Budget => return LogicalState::BudgetExhausted,
        Sat::Unsupported => return LogicalState::Unsupported,
        Sat::Yes => {}
    }
    fs.push((claim, true));
    let neg = sat(&fs);
    *fs.last_mut().unwrap() = (claim, false);
    let pos = sat(&fs);
    match (neg, pos) {
        (Sat::No, Sat::Yes) => LogicalState::True,
        (Sat::Yes, Sat::No) => LogicalState::False,
        (Sat::Yes, Sat::Yes) => LogicalState::Unknown,
        (Sat::Budget, _) | (_, Sat::Budget) => LogicalState::BudgetExhausted,
        _ => LogicalState::Unsupported,
    }
}

pub fn execute(case: &ProgramCase) -> Result<ProgramOutcome> {
    let mode = match case.mode.as_str() {
        "annotation_oracle" => SymbolMode::Oracle,
        "source" => SymbolMode::Source,
        "linked_source" => SymbolMode::Linked,
        "document_source" => SymbolMode::Document,
        "document_linked_source" => SymbolMode::DocumentLinked,
        _ => anyhow::bail!("unknown mode"),
    };
    ensure!(
        !case.premises.is_empty()
            && case.premises.len() <= MAX_RECORDS
            && !case.claims.is_empty()
            && case.claims.len() <= 10,
        "inventory bounds"
    );
    ensure!(
        match case.primitive.as_str() {
            "noul" => case.claims.len() == 1 && case.score_anchors.is_empty(),
            "choice" => case.claims.len() >= 2 && case.score_anchors.is_empty(),
            "score" =>
                case.claims.len() >= 2
                    && case.score_anchors.len() == case.claims.len()
                    && case.score_anchors.iter().all(|x| x.is_finite())
                    && case.score_anchors.windows(2).all(|x| x[0] < x[1]),
            _ => false,
        },
        "invalid primitive"
    );
    let mut ids = BTreeSet::new();
    ensure!(
        case.premises
            .iter()
            .chain(&case.claims)
            .all(|r| ids.insert(&r.id)),
        "duplicate id"
    );
    let premises = case
        .premises
        .iter()
        .map(|p| parse(p, mode))
        .collect::<Result<Vec<_>>>()?;
    let claims = case
        .claims
        .iter()
        .map(|p| parse(p, mode))
        .collect::<Result<Vec<_>>>()?;
    let refs: Vec<_> = premises.iter().collect();
    let mut states = Vec::new();
    let mut traces = Vec::new();
    for claim in &claims {
        let state = judge(&refs, claim);
        let mut basis: Vec<_> = (0..refs.len()).collect();
        if matches!(
            state,
            LogicalState::True | LogicalState::False | LogicalState::Inconsistent
        ) {
            let mut i = 0;
            while i < basis.len() {
                let trial: Vec<_> = basis
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, &x)| refs[x])
                    .collect();
                if judge(&trial, claim) == state {
                    basis.remove(i);
                } else {
                    i += 1;
                }
            }
        } else {
            basis.clear();
        }
        traces.push(
            case.premises
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    trace(
                        r,
                        mode,
                        basis.contains(&i) && state != LogicalState::Inconsistent,
                        basis.contains(&i) && state == LogicalState::Inconsistent,
                    )
                })
                .collect::<Result<Vec<_>>>()?,
        );
        states.push(state);
    }
    let winners: Vec<_> = states
        .iter()
        .enumerate()
        .filter_map(|(i, s)| (*s == LogicalState::True).then_some(i))
        .collect();
    let selected = (case.primitive != "noul"
        && winners.len() == 1
        && states.iter().filter(|s| **s == LogicalState::False).count() + 1 == states.len())
    .then(|| winners[0]);
    Ok(ProgramOutcome {
        states,
        selected_option: selected,
        ordinal_score: if case.primitive == "score" {
            selected.map(|i| case.score_anchors[i])
        } else {
            None
        },
        traces,
        claim_traces: case
            .claims
            .iter()
            .map(|r| trace(r, mode, false, false))
            .collect::<Result<Vec<_>>>()?,
        semantic_verified: false,
        action_authorized: false,
        status: "conditional_on_unverified_program",
    })
}

pub(crate) fn source_token_ranges(text: &str) -> Vec<[usize; 2]> {
    tokens(text)
        .into_iter()
        .map(|word| {
            let start = word.as_ptr() as usize - text.as_ptr() as usize;
            [start, start + word.len()]
        })
        .collect()
}

fn trace(
    r: &SourceProgram,
    mode: SymbolMode,
    decisive: bool,
    conflict_premise: bool,
) -> Result<SourceTrace> {
    let words = tokens(&r.text);
    let mut bindings = Vec::new();
    if mode != SymbolMode::Oracle {
        for (position, t) in r.program.iter().enumerate() {
            if t.starts_with('p') || t.starts_with('l') {
                let (identity, range) = pointer_token(t, mode)?;
                let span = words.get(range).context("invalid trace pointer")?;
                let start = span[0].as_ptr() as usize - r.text.as_ptr() as usize;
                let last = span.last().context("empty trace span")?;
                let end = last.as_ptr() as usize - r.text.as_ptr() as usize + last.len();
                bindings.push(SourceBinding {
                    program_token: position,
                    identity: identity.map(str::to_owned).unwrap_or_else(|| {
                        span.iter()
                            .map(|word| word.to_lowercase())
                            .collect::<Vec<_>>()
                            .join(" ")
                    }),
                    utf8_range: [start, end],
                });
            }
        }
    }
    Ok(SourceTrace {
        id: r.id.clone(),
        sha256: r.sha256.clone(),
        decisive,
        conflict_premise,
        program_sha256: digest(&serde_json::to_string(&r.program)?),
        source_bindings: bindings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn document_mode_binds_late_utf8_tokens_without_relaxing_legacy_limits() {
        let text = format!("{} Érica azul.", "contexto ".repeat(70));
        let s = SourceProgram {
            id: "source".into(),
            sha256: digest(&text),
            text,
            program: vec!["a1".into(), "p71-72".into(), "p70-71".into()],
        };
        assert!(parse(&s, SymbolMode::Source).is_err());
        assert!(parse(&s, SymbolMode::Document).is_ok());
        let trace = trace(&s, SymbolMode::Document, true, false).unwrap();
        let [a, b] = trace.source_bindings[1].utf8_range;
        assert_eq!(&s.text[a..b], "Érica");
        assert!(pointer_token("p255-257", SymbolMode::Document).is_err());
        assert!(pointer_token("l1:p70-71", SymbolMode::DocumentLinked).is_ok());
    }
    #[test]
    fn full_span_identity_distinguishes_partial_entities_and_preserves_utf8() {
        let p = source("p", "A válvula norte abre", "a1 p3 p1-3");
        let q = source("q", "A válvula sul abre", "a1 p3 p1-3");
        let mut case = ProgramCase {
            premises: vec![p],
            claims: vec![q],
            mode: "source".into(),
            primitive: "noul".into(),
            score_anchors: vec![],
        };
        let result = execute(&case).unwrap();
        assert_eq!(result.states, [LogicalState::Unknown]);
        assert_eq!(
            result.traces[0][0].source_bindings[1].identity,
            "válvula norte"
        );
        let [a, b] = result.traces[0][0].source_bindings[1].utf8_range;
        assert_eq!(&case.premises[0].text[a..b], "válvula norte");
        case.claims[0] = source("q", "A válvula norte abre", "a1 p3 p1-3");
        assert_eq!(execute(&case).unwrap().states, [LogicalState::True]);
        case.claims[0].program[2] = "p1-5".into();
        assert!(execute(&case).is_err());
    }

    #[test]
    fn inconsistent_inventory_traces_conflicting_premises_not_decisive_support() {
        let p = source("p", "Mira runs", "a1 p1 p0");
        let n = source("n", "Mira not runs", "not a1 p2 p0");
        let context = source("x", "Leo sleeps", "a1 p1 p0");
        let q = source("q", "Mira runs", "a1 p1 p0");
        let r = execute(&ProgramCase {
            premises: vec![p, n, context],
            claims: vec![q],
            mode: "source".into(),
            primitive: "noul".into(),
            score_anchors: vec![],
        })
        .unwrap();
        assert_eq!(r.states, [LogicalState::Inconsistent]);
        assert_eq!(r.traces[0].iter().filter(|t| t.conflict_premise).count(), 2);
        assert!(r.traces[0].iter().all(|t| !t.decisive));
        assert!(!r.traces[0][2].conflict_premise);
    }
    fn source(id: &str, text: &str, prog: &str) -> SourceProgram {
        SourceProgram {
            id: id.into(),
            text: text.into(),
            sha256: digest(text),
            program: prog.split_whitespace().map(str::to_owned).collect(),
        }
    }
    fn run(
        premises: Vec<SourceProgram>,
        claims: Vec<SourceProgram>,
        primitive: &str,
        anchors: Vec<f64>,
    ) -> ProgramOutcome {
        execute(&ProgramCase {
            premises,
            claims,
            mode: "annotation_oracle".into(),
            primitive: primitive.into(),
            score_anchors: anchors,
        })
        .unwrap()
    }
    #[test]
    fn multi_record_chain_and_open_world() {
        let a = source("a", "All birds fly", "all imp a1 n:bird v0 a1 n:fly v0");
        let b = source("b", "Pip is a bird", "a1 n:bird n:pip");
        let c = source("c", "Pip flies", "a1 n:fly n:pip");
        let out = run(vec![a.clone(), b.clone()], vec![c.clone()], "noul", vec![]);
        assert_eq!(out.states, [LogicalState::True]);
        assert!(out.traces[0].iter().all(|t| t.decisive));
        assert!(!out.semantic_verified && !out.action_authorized);
        assert_eq!(
            run(vec![a], vec![c], "noul", vec![]).states,
            [LogicalState::Unknown]
        );
    }
    #[test]
    fn contradiction_and_ordinal_require_refutation() {
        let a = source("a", "Pip is red", "a1 n:red n:pip");
        let b = source("b", "Pip is not red", "not a1 n:red n:pip");
        let y = source("yes", "Pip is red", "a1 n:red n:pip");
        let n = source("no", "Pip is not red", "not a1 n:red n:pip");
        let out = run(vec![a.clone()], vec![n, y.clone()], "score", vec![0., 7.]);
        assert_eq!(out.ordinal_score, Some(7.));
        assert_eq!(out.states, [LogicalState::False, LogicalState::True]);
        assert_eq!(
            run(vec![a, b], vec![y], "noul", vec![]).states,
            [LogicalState::Inconsistent]
        );
    }
    #[test]
    fn witnesses_do_not_assert_named_entity() {
        let p = source("a", "Some birds fly", "some and a1 n:bird v0 a1 n:fly v0");
        let q = source("b", "Pip flies", "a1 n:fly n:pip");
        assert_eq!(
            run(vec![p], vec![q], "noul", vec![]).states,
            [LogicalState::Unknown]
        );
        let p = source(
            "a",
            "Every person loves someone",
            "all some a2 n:love v0 v1",
        );
        let q = source("b", "Pip loves Sue", "a2 n:love n:pip n:sue");
        assert_eq!(
            run(vec![p], vec![q], "noul", vec![]).states,
            [LogicalState::Unsupported]
        );
    }
    #[test]
    fn source_bindings_reject_forgery_and_unbound_variables() {
        let p = source("p", "Pip flies", "a1 p1 p0");
        let q = source("q", "Pip flies", "a1 p1 p0");
        let mut case = ProgramCase {
            premises: vec![p],
            claims: vec![q],
            mode: "source".into(),
            primitive: "noul".into(),
            score_anchors: vec![],
        };
        assert_eq!(execute(&case).unwrap().states, [LogicalState::True]);
        case.claims[0].program[2] = "p2".into();
        assert!(execute(&case).is_err());
        case.claims[0].program[2] = "v0".into();
        assert!(execute(&case).is_err());
        case.claims[0].program[2] = "p0".into();
        case.claims[0].text.push('.');
        assert!(execute(&case).is_err());
    }

    #[test]
    fn linked_program_preserves_original_utf8_ranges() {
        let p = source("p", "Élio corre", "a1 l0:p1 l1:p0");
        let q = source("q", "Elio runs", "a1 l0:p1 l1:p0");
        let mut case = ProgramCase {
            premises: vec![p],
            claims: vec![q],
            mode: "linked_source".into(),
            primitive: "noul".into(),
            score_anchors: vec![],
        };
        let out = execute(&case).unwrap();
        assert_eq!(out.states, [LogicalState::True]);
        assert_eq!(source_token_ranges("Élio corre"), [[0, 5], [6, 11]]);
        let bindings = &out.traces[0][0].source_bindings;
        assert_eq!(bindings[0].utf8_range, [6, 11]);
        assert_eq!(bindings[1].utf8_range, [0, 5]);
        assert!(!out.semantic_verified && !out.action_authorized);
        case.claims[0].program[2] = "l1:p2".into();
        assert!(execute(&case).is_err());
    }
}
