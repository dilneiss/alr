//! Exact mixed-property formulae over finite Boolean worlds.
//! A typed atomic observation constrains a world; unparsed prose cannot.
//! Numeric and binary predicates are independent in the partition proof,
//! which deliberately overapproximates possible worlds.
use super::event_frames::{event_dates_in_scope, parse_event, EventKey};
use super::{
    atomic_binary_state_relation, atomic_numeric_interval_relation, numbered_property_identity,
    numeric_interval_frame, parse_property_document,
};
use crate::quantity::{DecimalValue, QuantitativeVerdict, SymbolicOptionProof};
use std::cmp::Ordering;
use std::collections::BTreeSet;

const MAX_ATOMS: usize = 8;
const MAX_RECORDS: usize = 8;
const MAX_FORMULA_BYTES: usize = 4096;

#[derive(Clone, Debug)]
enum Formula {
    Atom(usize),
    Not(Box<Self>),
    And(Vec<Self>),
    Or(Vec<Self>),
    Count {
        lower: usize,
        upper: usize,
        children: Vec<Self>,
    },
    Implies(Box<Self>, Box<Self>),
}

impl Formula {
    fn variables(&self) -> usize {
        match self {
            Self::Atom(i) => 1 << i,
            Self::Not(child) => child.variables(),
            Self::And(children) | Self::Or(children) | Self::Count { children, .. } => children
                .iter()
                .fold(0, |mask, child| mask | child.variables()),
            Self::Implies(a, b) => a.variables() | b.variables(),
        }
    }

    fn independent_constraints(self, out: &mut Vec<Self>) {
        match self {
            Self::And(children) => {
                for child in children {
                    child.independent_constraints(out);
                }
            }
            other => out.push(other),
        }
    }

    fn holds(&self, world: usize) -> bool {
        match self {
            Self::Atom(i) => world & (1 << i) != 0,
            Self::Not(child) => !child.holds(world),
            Self::And(children) => children.iter().all(|c| c.holds(world)),
            Self::Or(children) => children.iter().any(|c| c.holds(world)),
            Self::Count {
                lower,
                upper,
                children,
            } => {
                let count = children.iter().filter(|c| c.holds(world)).count();
                (*lower..=*upper).contains(&count)
            }
            Self::Implies(antecedent, consequent) => {
                !antecedent.holds(world) || consequent.holds(world)
            }
        }
    }
}

#[derive(Clone, Debug)]
struct Atom {
    text: String,
    identity: (String, String),
    numeric: bool,
    event: Option<EventKey>,
    open_state: Option<OpenState>,
    causal: Option<(EventKey, EventKey)>,
}

/// Opposed integrity predicates are contraries, not Boolean complements.
/// A damaged item need not be broken; an item not broken need not be intact.
/// These physical-state assertions use the same complete numbered-property
/// syntax as the existing exact-state parser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Integrity {
    Intact,
    Broken,
    Damaged,
    Cracked,
    Torn,
    Punctured,
    Ruptured,
    Shattered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OpenState {
    identity: (String, String),
    predicate: Integrity,
    negated: bool,
}

impl Integrity {
    fn contrary(self, other: Self) -> bool {
        (self == Self::Intact) != (other == Self::Intact)
    }
}

fn open_state(text: &str) -> Option<OpenState> {
    let text = text.trim();
    let text = text.strip_suffix('.').unwrap_or(text).trim_end();
    if !text.starts_with("The ") {
        return None;
    }
    let (_, tail) = text.split_once(" is ")?;
    // The existing strict parser checks modality, temporal qualifiers,
    // quotations, coordination and unresolved anaphora.
    super::strict_binary_tokens(text)?;
    let (predicate, negated) = tail
        .strip_prefix("not ")
        .map_or((tail, false), |p| (p, true));
    let predicate = match predicate {
        "intact" => Integrity::Intact,
        "broken" => Integrity::Broken,
        "damaged" => Integrity::Damaged,
        "cracked" => Integrity::Cracked,
        "torn" => Integrity::Torn,
        "punctured" => Integrity::Punctured,
        "ruptured" => Integrity::Ruptured,
        "shattered" => Integrity::Shattered,
        _ => return None,
    };
    let identity = numbered_property_identity(text)?;
    subject_kind(&identity.0)?;
    Some(OpenState {
        identity,
        predicate,
        negated,
    })
}

#[derive(Default)]
struct Parser {
    atoms: Vec<Atom>,
}

fn subject_kind(subject: &str) -> Option<&str> {
    let (kind, id) = subject.rsplit_once(' ')?;
    (!kind.is_empty()
        && !id.is_empty()
        && !id.starts_with('0')
        && id.bytes().all(|b| b.is_ascii_digit()))
    .then_some(kind)
}

fn normalize_subject(subject: &str) -> String {
    let name = subject.trim().to_lowercase();
    ["the ", "o ", "a "]
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(&name)
        .to_owned()
}

// Only explicit balanced parentheses license mixed operator precedence.
fn split_top(text: &str, operators: &[&str]) -> Option<Vec<(usize, usize)>> {
    let mut depth = 0usize;
    let mut start = 0;
    let mut parts = Vec::new();
    for (i, ch) in text.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            _ if depth == 0 => {
                if let Some(op) = operators.iter().find(|op| text[i..].starts_with(**op)) {
                    if i < start {
                        continue;
                    }
                    parts.push((start, i));
                    start = i + op.len();
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    parts.push((start, text.len()));
    Some(parts)
}

fn outer_group(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('(')?.strip_suffix(')')?;
    let mut depth = 0usize;
    for c in inner.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    (depth == 0).then_some(inner)
}

impl Parser {
    fn parse(&mut self, text: &str, depth: usize, allow_new: bool) -> Option<Formula> {
        let text = text.trim().trim_end_matches('.').trim();
        if text.is_empty() || text.len() > MAX_FORMULA_BYTES || depth > 12 {
            return None;
        }
        // Explicit natural-language conditional rules use complete
        // factual clauses. Hypothetical, modal, or normative operands
        // are not promoted to observed facts.
        for (prefix, separator) in [
            ("If ", ", then "),
            ("if ", ", then "),
            ("Se ", ", então "),
            ("se ", ", então "),
            ("se ", ", entao "),
        ] {
            if let Some(rest) = text.strip_prefix(prefix) {
                let parts = split_top(rest, &[separator])?;
                if let [(a, b), (c, d)] = parts.as_slice() {
                    let antecedent = rest[*a..*b].trim();
                    let consequent = rest[*c..*d].trim();
                    if !antecedent.contains(['(', ')'])
                        && !consequent.contains(['(', ')'])
                        && parse_event(antecedent).is_some()
                        && parse_event(consequent).is_some()
                    {
                        return Some(Formula::Implies(
                            Box::new(self.atom(antecedent, allow_new)?),
                            Box::new(self.atom(consequent, allow_new)?),
                        ));
                    }
                }
            }
        }
        // Causation is a separate, explicitly asserted directed predicate.
        // A conjunction or conditional can never create its relation bit.
        let causal_parts = split_top(text, &[" because ", " porque "])?;
        if let [(a, b), (c, d)] = causal_parts.as_slice() {
            let effect_text = text[*a..*b].trim();
            let cause_text = text[*c..*d].trim();
            let effect = parse_event(effect_text)?;
            let cause = parse_event(cause_text)?;
            if effect.negated
                || cause.negated
                || !cause.key.can_precede(&effect.key)
                || cause.key == effect.key
            {
                return None;
            }
            let cause_formula = self.atom(cause_text, allow_new)?;
            let effect_formula = self.atom(effect_text, allow_new)?;
            let key = (cause.key, effect.key);
            let i = if let Some(i) = self
                .atoms
                .iter()
                .position(|a| a.causal.as_ref() == Some(&key))
            {
                i
            } else {
                if !allow_new || self.atoms.len() >= MAX_ATOMS {
                    return None;
                }
                let i = self.atoms.len();
                self.atoms.push(Atom {
                    text: text.to_owned(),
                    identity: (String::new(), String::new()),
                    numeric: false,
                    event: None,
                    open_state: None,
                    causal: Some(key),
                });
                i
            };
            // An affirmative explicit causal assertion establishes both
            // endpoint events. Negating the relation does not negate
            // either endpoint individually.
            return Some(Formula::And(vec![
                cause_formula,
                effect_formula,
                Formula::Atom(i),
            ]));
        }
        if causal_parts.len() != 1 {
            return None;
        }
        // A numeric atom may itself contain an interval conjunction.
        if !text.contains(['(', ')']) {
            if let Some(atom) = self.atom(text, allow_new) {
                return Some(atom);
            }
            // In ungrouped natural prose, accept coordination only when
            // every operand is independently parsed and at least one is
            // an event. No mixed operator precedence or implicit subject.
            let and = split_top(text, &[" and ", " e "])?;
            let or = split_top(text, &[" or ", " ou "])?;
            if and.len() > 1 && or.len() > 1 {
                return None;
            }
            let (parts, conjunction) = if and.len() > 1 {
                (and, true)
            } else {
                (or, false)
            };
            if !(2..=MAX_ATOMS).contains(&parts.len())
                || !parts
                    .iter()
                    .any(|(a, b)| parse_event(text[*a..*b].trim()).is_some())
            {
                return None;
            }
            let children = parts
                .into_iter()
                .map(|(a, b)| self.atom(text[a..b].trim(), allow_new))
                .collect::<Option<Vec<_>>>()?;
            return Some(if conjunction {
                Formula::And(children)
            } else {
                Formula::Or(children)
            });
        }
        // A fully stated factual implication is a constraint on worlds.
        // It does not independently assert its antecedent or consequent,
        // and it is not a causal intervention or an action authorization.
        for (prefix, separators) in [
            ("if ", &[" then "][..]),
            ("se ", &[" então ", " entao "][..]),
        ] {
            if let Some(rest) = text.strip_prefix(prefix) {
                let parts = split_top(rest, separators)?;
                let [(a, b), (c, d)] = parts.as_slice() else {
                    return None;
                };
                let antecedent = outer_group(rest[*a..*b].trim_end_matches(',').trim())?;
                let consequent = outer_group(rest[*c..*d].trim())?;
                return Some(Formula::Implies(
                    Box::new(self.parse(antecedent, depth + 1, allow_new)?),
                    Box::new(self.parse(consequent, depth + 1, allow_new)?),
                ));
            }
        }
        // Count a finite, explicitly enumerated set of distinct propositions.
        // No open-world quantification over implicit populations.
        for (prefix, separator, kind) in [
            ("exactly ", " of ", 0),
            ("at least ", " of ", 1),
            ("at most ", " of ", 2),
            ("exatamente ", " de ", 0),
            ("pelo menos ", " de ", 1),
            ("no máximo ", " de ", 2),
        ] {
            if let Some(rest) = text.strip_prefix(prefix) {
                let (count, body) = rest.split_once(separator)?;
                let count: usize = count.parse().ok()?;
                let parts = split_top(body, &[", "])?;
                if !(2..=MAX_ATOMS).contains(&parts.len()) || count > parts.len() {
                    return None;
                }
                let children = parts
                    .into_iter()
                    .map(|(a, b)| self.parse(outer_group(body[a..b].trim())?, depth + 1, allow_new))
                    .collect::<Option<Vec<_>>>()?;
                // Repeated equivalent propositions cannot inflate a count.
                for (i, a) in children.iter().enumerate() {
                    if children[..i].iter().any(|b| {
                        (0..1 << self.atoms.len()).all(|world| a.holds(world) == b.holds(world))
                    }) {
                        return None;
                    }
                }
                let (lower, upper) = match kind {
                    0 => (count, count),
                    1 => (count, children.len()),
                    _ => (0, count),
                };
                return Some(Formula::Count {
                    lower,
                    upper,
                    children,
                });
            }
        }
        let or = split_top(text, &[" or ", " ou "])?;
        let and = split_top(text, &[" and ", " e "])?;
        if or.len() > 1 && and.len() > 1 {
            return None; // mixed precedence requires explicit grouping
        }
        for (parts, conjunction) in [(or, false), (and, true)] {
            if parts.len() > 1 {
                if parts.len() > MAX_ATOMS {
                    return None;
                }
                let children = parts
                    .into_iter()
                    .map(|(a, b)| self.parse(text[a..b].trim(), depth + 1, allow_new))
                    .collect::<Option<Vec<_>>>()?;
                return Some(if conjunction {
                    Formula::And(children)
                } else {
                    Formula::Or(children)
                });
            }
        }
        if let Some(inner) = outer_group(text) {
            return self.parse(inner, depth + 1, allow_new);
        }
        for prefix in ["not ", "não ", "nao "] {
            if let Some(rest) = text.strip_prefix(prefix) {
                let inner = outer_group(rest.trim())?;
                return Some(Formula::Not(Box::new(self.parse(
                    inner,
                    depth + 1,
                    allow_new,
                )?)));
            }
        }
        None
    }

    fn atom(&mut self, text: &str, allow_new: bool) -> Option<Formula> {
        if let Some(frame) = parse_event(text) {
            let i = if let Some(i) = self
                .atoms
                .iter()
                .position(|a| a.event.as_ref() == Some(&frame.key))
            {
                i
            } else {
                if !allow_new || self.atoms.len() >= MAX_ATOMS {
                    return None;
                }
                let i = self.atoms.len();
                self.atoms.push(Atom {
                    text: text.to_owned(),
                    identity: (String::new(), String::new()),
                    numeric: false,
                    event: Some(frame.key),
                    open_state: None,
                    causal: None,
                });
                i
            };
            let atom = Formula::Atom(i);
            return Some(if frame.negated {
                Formula::Not(Box::new(atom))
            } else {
                atom
            });
        }
        let identity = numbered_property_identity(text)?;
        subject_kind(&identity.0)?;
        let numeric = numeric_interval_frame(text).is_some_and(|f| f.observed.is_none());
        let state = open_state(text);
        if !numeric && state.is_none() && atomic_binary_state_relation(text, text) != Some(true) {
            return None;
        }
        if let Some(state) = state.as_ref() {
            if let Some((i, other)) = self.atoms.iter().enumerate().find_map(|(i, a)| {
                let other = a.open_state.as_ref()?;
                (state.identity == other.identity && state.predicate == other.predicate)
                    .then_some((i, other))
            }) {
                return Some(if state.negated == other.negated {
                    Formula::Atom(i)
                } else {
                    Formula::Not(Box::new(Formula::Atom(i)))
                });
            }
        }
        if let Some(i) = self.atoms.iter().position(|a| a.text == text) {
            return Some(Formula::Atom(i));
        }
        // Complete complementary binary states share an axis. Numeric
        // predicates only unify when exactly identical; other intervals remain
        // independent variables, a safe overapproximation for partition checks.
        if numeric {
            let frame = numeric_interval_frame(text)?;
            for (i, a) in self.atoms.iter().enumerate().filter(|(_, a)| a.numeric) {
                if a.identity != identity {
                    continue;
                }
                let other = numeric_interval_frame(&a.text)?;
                if frame.scope != other.scope || frame.family != other.family {
                    continue;
                }
                if let ((Some(lo), None), (None, Some(hi))) | ((None, Some(hi)), (Some(lo), None)) =
                    ((frame.lower, frame.upper), (other.lower, other.upper))
                {
                    if lo.cmp_exact(&hi).ok()? == Ordering::Equal {
                        return Some(Formula::Not(Box::new(Formula::Atom(i))));
                    }
                }
            }
        } else {
            for (i, a) in self
                .atoms
                .iter()
                .enumerate()
                .filter(|(_, a)| !a.numeric && a.event.is_none() && a.causal.is_none())
            {
                if let Some(equal) = atomic_binary_state_relation(text, &a.text) {
                    let atom = Formula::Atom(i);
                    return Some(if equal {
                        atom
                    } else {
                        Formula::Not(Box::new(atom))
                    });
                }
            }
        }
        if !allow_new || self.atoms.len() >= MAX_ATOMS {
            return None;
        }
        let i = self.atoms.len();
        self.atoms.push(Atom {
            text: text.to_owned(),
            identity,
            numeric,
            event: None,
            open_state: state,
            causal: None,
        });
        Some(Formula::Atom(i))
    }

    fn subject(&self) -> Option<&str> {
        let subject = if let Some(property) = self
            .atoms
            .iter()
            .find(|a| a.event.is_none() && a.causal.is_none())
        {
            property.identity.0.as_str()
        } else {
            // A pure event graph must share one uniquely identified anchor.
            // Names alone do not license cross-document entity resolution.
            let mut subjects: Vec<_> = self
                .atoms
                .first()?
                .event
                .as_ref()?
                .numbered_subjects()
                .filter(|subject| {
                    self.atoms.iter().all(|atom| {
                        atom.event
                            .as_ref()
                            .is_some_and(|event| event.contains_subject(subject))
                            || atom.causal.as_ref().is_some_and(|(cause, effect)| {
                                cause.contains_subject(subject) && effect.contains_subject(subject)
                            })
                    })
                })
                .collect();
            subjects.sort_unstable();
            subjects.dedup();
            if subjects.len() != 1 {
                return None;
            }
            subjects[0]
        };
        self.atoms
            .iter()
            .all(|a| {
                if let Some((cause, effect)) = a.causal.as_ref() {
                    cause.contains_subject(subject) && effect.contains_subject(subject)
                } else {
                    a.event
                        .as_ref()
                        .map_or_else(|| a.identity.0 == subject, |e| e.contains_subject(subject))
                }
            })
            .then_some(subject)
    }

    fn mixed(&self) -> bool {
        let event = self.atoms.iter().any(|a| a.event.is_some());
        (event && (self.atoms.iter().any(|a| a.event.is_none()) || self.subject().is_some()))
            || (self.atoms.iter().any(|a| a.numeric) && self.atoms.iter().any(|a| !a.numeric))
    }

    fn world_compatible(&self, world: usize) -> bool {
        for (i, a) in self.atoms.iter().enumerate() {
            let Some(a) = &a.open_state else {
                continue;
            };
            let asserted = (world & (1 << i) != 0) != a.negated;
            if !asserted {
                continue;
            }
            for (j, b) in self.atoms.iter().enumerate().skip(i + 1) {
                let Some(b) = &b.open_state else {
                    continue;
                };
                if a.identity == b.identity
                    && a.predicate.contrary(b.predicate)
                    && ((world & (1 << j) != 0) != b.negated)
                {
                    return false;
                }
            }
        }
        true
    }
}

struct Inventory {
    parser: Parser,
    winners: Vec<Option<usize>>,
}

fn inventory(
    options: &[&str],
    expected_subject: Option<&str>,
) -> Result<Inventory, SymbolicOptionProof> {
    use SymbolicOptionProof::{NotApplicable, Unresolved};
    if !(2..=8).contains(&options.len()) {
        return Err(NotApplicable);
    }
    let mut parser = Parser::default();
    let formulas = options
        .iter()
        .map(|s| parser.parse(s, 0, true))
        .collect::<Option<Vec<_>>>();
    let Some(formulas) = formulas else {
        return Err(if parser.mixed() {
            Unresolved
        } else {
            NotApplicable
        });
    };
    if !parser.mixed()
        || (parser.atoms.len() < 2 && !parser.atoms.iter().any(|a| a.event.is_some()))
    {
        return Err(NotApplicable);
    }
    if !options.iter().any(|s| s.contains('(')) && !parser.atoms.iter().any(|a| a.event.is_some()) {
        return Err(NotApplicable);
    }
    let subject = parser.subject().ok_or(Unresolved)?;
    if expected_subject.is_some_and(|s| normalize_subject(s) != subject) {
        return Err(Unresolved);
    }
    let mut winners = Vec::new();
    let permits_uncovered = parser.atoms.iter().any(|a| a.open_state.is_some());
    for world in 0..(1 << parser.atoms.len()) {
        if !parser.world_compatible(world) {
            winners.push(None);
            continue;
        }
        let mut matches = formulas.iter().enumerate().filter(|(_, f)| f.holds(world));
        let first = matches.next().map(|(i, _)| i);
        if first.is_none() && !permits_uncovered {
            return Err(Unresolved);
        }
        if matches.next().is_some() {
            return Err(Unresolved);
        }
        winners.push(first);
    }
    if (0..options.len()).any(|i| !winners.contains(&Some(i))) {
        return Err(Unresolved);
    }
    Ok(Inventory { parser, winners })
}

#[derive(Clone, Copy)]
struct Bounds {
    lo: Option<DecimalValue>,
    hi: Option<DecimalValue>,
    exact: Option<DecimalValue>,
}

impl Bounds {
    fn intersect(&mut self, other: Self) -> Option<bool> {
        if let Some(v) = other.lo {
            if match self.lo {
                Some(old) => v.cmp_exact(&old).ok()? == Ordering::Greater,
                None => true,
            } {
                self.lo = Some(v);
            }
        }
        if let Some(v) = other.hi {
            if match self.hi {
                Some(old) => v.cmp_exact(&old).ok()? == Ordering::Less,
                None => true,
            } {
                self.hi = Some(v);
            }
        }
        if let Some(v) = other.exact {
            if let Some(old) = self.exact {
                if v.cmp_exact(&old).ok()? != Ordering::Equal {
                    return Some(false);
                }
            }
            self.exact = Some(v);
        }
        if let (Some(lo), Some(hi)) = (self.lo, self.hi) {
            if lo.cmp_exact(&hi).ok()? != Ordering::Less {
                return Some(false);
            }
        }
        if let Some(v) = self.exact {
            if let Some(lo) = self.lo {
                if v.cmp_exact(&lo).ok()? == Ordering::Less {
                    return Some(false);
                }
            }
            if let Some(hi) = self.hi {
                if v.cmp_exact(&hi).ok()? != Ordering::Less {
                    return Some(false);
                }
            }
        }
        Some(true)
    }

    fn relation(&self, claim: &super::NumericIntervalFrame<'_>) -> Option<Option<bool>> {
        if let Some(value) = self.exact {
            return Some(Some(claim.contains_observation(value)?));
        }
        let within_lower = match (self.lo, claim.lower) {
            (_, None) => true,
            (Some(a), Some(b)) => a.cmp_exact(&b).ok()? != Ordering::Less,
            _ => false,
        };
        let within_upper = match (self.hi, claim.upper) {
            (_, None) => true,
            (Some(a), Some(b)) => a.cmp_exact(&b).ok()? != Ordering::Greater,
            _ => false,
        };
        if within_lower && within_upper {
            return Some(Some(true));
        }
        for (hi, lo) in [(self.hi, claim.lower), (claim.upper, self.lo)] {
            if let (Some(hi), Some(lo)) = (hi, lo) {
                if hi.cmp_exact(&lo).ok()? != Ordering::Greater {
                    return Some(Some(false));
                }
            }
        }
        Some(None)
    }
}

fn resolve_local_reference(text: &str, antecedents: &BTreeSet<String>) -> Option<String> {
    // Only explicit identity anaphora are eligible, with one exact nominal
    // kind and one earlier numbered entity. No pronoun or nearest-entity guess.
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out = Vec::with_capacity(words.len());
    let mut changed = false;
    let mut i = 0;
    while i < words.len() {
        let marker = words.get(i + 1).map(|s| s.to_lowercase());
        let article = words[i].to_lowercase();
        if matches!(
            (article.as_str(), marker.as_deref()),
            ("the", Some("same")) | ("o", Some("mesmo")) | ("a", Some("mesma"))
        ) {
            let noun = *words.get(i + 2)?;
            let punctuation = if noun.ends_with('.') { "." } else { "" };
            let noun = noun.trim_end_matches('.');
            let kind = noun.to_lowercase();
            let mut matches = antecedents
                .iter()
                .filter(|entity| subject_kind(entity) == Some(kind.as_str()));
            let entity = matches.next()?;
            if matches.next().is_some() {
                return None;
            }
            out.push(words[i].to_owned());
            out.push(format!("{entity}{punctuation}"));
            changed = true;
            i += 3;
        } else {
            out.push(words[i].to_owned());
            i += 1;
        }
    }
    Some(if changed {
        out.join(" ")
    } else {
        text.to_owned()
    })
}

fn statements(record: &str) -> Option<Vec<String>> {
    if record.len() > 16 * 1024 || record.contains(['"', '“', '”', '«', '»', '?', '!', ';', ':'])
    {
        return None;
    }
    if let Some(doc) = parse_property_document(record) {
        return Some(
            doc.iter()
                .map(|s| record[s.range.clone()].to_owned())
                .collect(),
        );
    }
    // Full source traversal, preserving each original UTF-8 sentence.
    // Decimal points are not sentence boundaries.
    let mut out = Vec::new();
    let mut antecedents = BTreeSet::new();
    let mut start = 0;
    for end in record
        .char_indices()
        .filter_map(|(i, c)| {
            (c == '.'
                && record[i + 1..]
                    .chars()
                    .next()
                    .is_some_and(char::is_whitespace))
            .then_some(i + 1)
        })
        .chain(std::iter::once(record.len()))
    {
        let part = record[start..end].trim();
        start = end;
        if part.is_empty() {
            continue;
        }
        if out.len() >= 64 {
            return None;
        }
        let resolved = resolve_local_reference(part, &antecedents)?;
        if let Some(frame) = parse_event(&resolved) {
            // Negated events still mention their participants. Omitting them
            // would turn an ambiguous later reference into a false singleton.
            antecedents.extend(frame.key.numbered_subjects().map(str::to_owned));
        } else if let Some((identity, _)) = numbered_property_identity(&resolved) {
            if numeric_interval_frame(&resolved).is_none()
                && open_state(&resolved).is_none()
                && atomic_binary_state_relation(&resolved, &resolved) != Some(true)
            {
                return None;
            }
            antecedents.insert(identity);
        } else {
            return None;
        }
        out.push(resolved);
    }
    (!out.is_empty()).then_some(out)
}

enum Models {
    Valid(Vec<usize>),
    Inconsistent,
}

// Complete, bounded source traversal. Unrecognized qualifiers or subject
// aliases prevent proof; formulas constrain whole worlds, not each operand.
fn models(parser: &Parser, records: &[&str]) -> Option<Models> {
    if !(1..=MAX_RECORDS).contains(&records.len()) {
        return None;
    }
    let subject = parser.subject()?;
    let kind = subject_kind(subject)?;
    // A query may depend on an intermediate event not named by any answer
    // option. Discover all fully parsed compound constraints before model
    // enumeration, preserving the original query indices.
    let query_variables = (1 << parser.atoms.len()) - 1;
    let mut expanded = Parser {
        atoms: parser.atoms.clone(),
    };
    let mut compound_records = BTreeSet::new();
    let mut constraints = Vec::new();
    let event_graph = parser.atoms.iter().any(|a| a.event.is_some());
    if event_graph {
        for (index, record) in records.iter().enumerate() {
            if record.trim_end_matches('.').contains(". ") {
                continue;
            }
            let mut trial = Parser {
                atoms: expanded.atoms.clone(),
            };
            if let Some(formula) = trial.parse(record, 0, true) {
                if matches!(
                    formula,
                    Formula::And(_)
                        | Formula::Or(_)
                        | Formula::Implies(_, _)
                        | Formula::Count { .. }
                ) || record.contains(['(', ')'])
                {
                    if trial.subject() != Some(subject) {
                        return None;
                    }
                    expanded = trial;
                    compound_records.insert(index);
                    formula.independent_constraints(&mut constraints);
                }
            }
        }
    }
    let parser = &expanded;
    // Restrict the proof to the connected proposition graph. An unrelated
    // inconsistent event cannot make every proposition follow by explosion.
    let mut relevant = query_variables;
    loop {
        let previous = relevant;
        for constraint in &constraints {
            let mask = constraint.variables();
            if mask & relevant != 0 {
                relevant |= mask;
            }
        }
        if previous == relevant {
            break;
        }
    }
    let mut worlds: Vec<_> = (0..1 << parser.atoms.len())
        .filter(|&world| parser.world_compatible(world))
        .collect();
    for constraint in &constraints {
        if constraint.variables() & relevant != 0 {
            worlds.retain(|&world| constraint.holds(world));
        }
    }
    let mut bounds = vec![None::<Bounds>; parser.atoms.len()];
    let mut inconsistent = false;
    let mut observed_states: Vec<OpenState> = Vec::new();
    for (index, record) in records.iter().enumerate() {
        if compound_records.contains(&index) {
            continue;
        }
        if parser.atoms.iter().any(|a| a.event.is_some())
            && !record.trim_end_matches('.').contains(". ")
        {
            let mut copy = Parser {
                atoms: parser.atoms.clone(),
            };
            if let Some(formula) = copy.parse(record, 0, false) {
                // Atomic numeric observations still need exact bounds and
                // conflict checks. Only an explicitly compound sentence is
                // admitted as a formula here.
                if matches!(
                    formula,
                    Formula::And(_)
                        | Formula::Or(_)
                        | Formula::Implies(_, _)
                        | Formula::Count { .. }
                ) {
                    worlds.retain(|&world| formula.holds(world));
                    continue;
                }
            }
        }
        if record.contains(['(', ')']) {
            let mut copy = Parser {
                atoms: parser.atoms.clone(),
            };
            let formula = copy.parse(record, 0, false)?;
            worlds.retain(|&world| formula.holds(world));
            continue;
        }
        for statement in statements(record)? {
            let text = statement.as_str();
            if let Some(frame) = parse_event(text) {
                if !parser.atoms.iter().any(|a| a.event.is_some()) {
                    return None;
                }
                if !frame.key.contains_subject(subject) {
                    return None;
                }
                for (i, atom) in parser.atoms.iter().enumerate() {
                    if relevant & (1 << i) != 0 && atom.event.as_ref() == Some(&frame.key) {
                        worlds.retain(|world| (world & (1 << i) != 0) != frame.negated);
                    }
                }
                continue;
            }
            let identity = numbered_property_identity(text)?;
            if identity.0 != subject {
                if subject_kind(&identity.0) != Some(kind) {
                    return None;
                }
                continue;
            }
            if let Some(observed) = open_state(text) {
                if !parser.atoms.iter().any(|a| a.open_state.is_some()) {
                    return None;
                }
                if observed_states.iter().any(|prior| {
                    prior.identity == observed.identity
                        && ((prior.predicate == observed.predicate
                            && prior.negated != observed.negated)
                            || (!prior.negated
                                && !observed.negated
                                && prior.predicate.contrary(observed.predicate)))
                }) {
                    inconsistent = true;
                }
                observed_states.push(observed.clone());
                for (i, atom) in parser.atoms.iter().enumerate() {
                    if relevant & (1 << i) == 0 {
                        continue;
                    }
                    let Some(claim) = atom.open_state.as_ref() else {
                        continue;
                    };
                    if observed.identity != claim.identity {
                        continue;
                    }
                    let truth = if observed.predicate == claim.predicate {
                        Some(observed.negated == claim.negated)
                    } else if !observed.negated && observed.predicate.contrary(claim.predicate) {
                        Some(claim.negated)
                    } else {
                        None
                    };
                    if let Some(value) = truth {
                        worlds.retain(|world| (world & (1 << i) != 0) == value);
                    }
                }
                continue;
            }
            for (i, atom) in parser.atoms.iter().enumerate() {
                if relevant & (1 << i) == 0 || atom.event.is_some() || atom.causal.is_some() {
                    continue;
                }
                if atom.open_state.is_some() {
                    // A different typed observation of the same property
                    // cannot silently settle an integrity predicate.
                    if identity == atom.identity {
                        return None;
                    }
                    continue;
                }
                if identity.1 != atom.identity.1 {
                    // Shared final noun can denote an alias, not a safe axis.
                    if identity.1.split_whitespace().last()
                        == atom.identity.1.split_whitespace().last()
                    {
                        return None;
                    }
                    continue;
                }
                let verdict = if atom.numeric {
                    let observed = numeric_interval_frame(text)?;
                    let claim = numeric_interval_frame(&atom.text)?;
                    if observed.scope != claim.scope || observed.family != claim.family {
                        return None;
                    }
                    let v = Bounds {
                        lo: observed.lower,
                        hi: observed.upper,
                        exact: observed.observed,
                    };
                    if let Some(previous) = &mut bounds[i] {
                        inconsistent |= !previous.intersect(v)?;
                    } else {
                        bounds[i] = Some(v);
                    }
                    match atomic_numeric_interval_relation(text, &atom.text)? {
                        QuantitativeVerdict::True => Some(true),
                        QuantitativeVerdict::False => Some(false),
                        QuantitativeVerdict::Unknown => None,
                        _ => return None,
                    }
                } else {
                    Some(atomic_binary_state_relation(text, &atom.text)?)
                };
                if let Some(value) = verdict {
                    worlds.retain(|world| (world & (1 << i) != 0) == value);
                }
            }
        }
    }
    // The intersection can entail a bounded predicate that neither
    // individual interval entails. Retain the full source inventory.
    if !inconsistent {
        for (i, bound) in bounds.iter().enumerate() {
            if let Some(bound) = bound {
                let claim = numeric_interval_frame(&parser.atoms[i].text)?;
                if let Some(value) = bound.relation(&claim)? {
                    worlds.retain(|world| (world & (1 << i) != 0) == value);
                }
            }
        }
    }
    if inconsistent || worlds.is_empty() {
        Some(Models::Inconsistent)
    } else {
        Some(Models::Valid(worlds))
    }
}

pub(crate) fn mixed_formula_options(
    records: &[&str],
    options: &[&str],
    expected_subject: Option<&str>,
) -> SymbolicOptionProof {
    use SymbolicOptionProof::*;
    // Distinguish an invalid subject binding from a nonmatching grammar.
    let inv = match inventory(options, expected_subject) {
        Ok(inv) => inv,
        Err(status) => return status,
    };
    let Some(Models::Valid(worlds)) = models(&inv.parser, records) else {
        return Unresolved;
    };
    let query_mask = inv.winners.len() - 1;
    let Some(first) = inv.winners[worlds[0] & query_mask] else {
        return Unresolved;
    };
    if worlds
        .iter()
        .all(|&w| inv.winners[w & query_mask] == Some(first))
    {
        Unique(first)
    } else {
        Unresolved
    }
}

pub(crate) fn mixed_formula_relation(record: &str, claim: &str) -> Option<bool> {
    let mut parser = Parser::default();
    let formula = parser.parse(claim, 0, true)?;
    if !parser.mixed() {
        return None;
    }
    let Models::Valid(worlds) = models(&parser, &[record])? else {
        return None;
    };
    let first = formula.holds(worlds[0]);
    worlds
        .iter()
        .all(|&w| formula.holds(w) == first)
        .then_some(first)
}

/// Restrict the new shared Noul proof to fully parsed event-bearing claims
/// with a canonical common anchor. This never broadens the legacy property
/// or lexical acceptance path.
pub(crate) fn event_formula_claim(claim: &str) -> bool {
    let mut parser = Parser::default();
    parser.parse(claim, 0, true).is_some()
        && parser.mixed()
        && parser.atoms.iter().any(|a| a.event.is_some())
        && parser.subject().is_some()
}

pub(crate) fn mixed_formula_temporal_scope(
    records: &[&str],
    descriptions: &[&str],
    reference_time: Option<&str>,
) -> bool {
    event_dates_in_scope(records, reference_time)
        && event_dates_in_scope(descriptions, reference_time)
}

/// Context may be returned only from a fully checked, consistent active
/// inventory. A missing parse or exhausted budget is not a checked source.
pub(crate) fn mixed_formula_checked_inventory(
    records: &[&str],
    options: &[&str],
    subject: Option<&str>,
) -> bool {
    inventory(options, subject)
        .is_ok_and(|inv| matches!(models(&inv.parser, records), Some(Models::Valid(_))))
}

pub(crate) fn mixed_formula_conflict(
    records: &[&str],
    options: &[&str],
    subject: Option<&str>,
) -> Option<Vec<usize>> {
    let inv = inventory(options, subject).ok()?;
    if !matches!(models(&inv.parser, records)?, Models::Inconsistent) {
        return None;
    }
    let mut indices: Vec<_> = (0..records.len()).collect();
    let mut i = 0;
    while i < indices.len() && indices.len() > 1 {
        let trial: Vec<_> = indices
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, &idx)| records[idx])
            .collect();
        if matches!(models(&inv.parser, &trial), Some(Models::Inconsistent)) {
            indices.remove(i);
        } else {
            i += 1;
        }
    }
    Some(indices)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auxiliary_event_nodes_allow_chained_entailment_without_converse() {
        let a = "The technician repaired the valve 712";
        let b = "The inspector inspected the valve 712";
        let c = "The installer installed the valve 712";
        let no = "The installer did not install the valve 712";
        let ab = format!("If {a}, then {b}");
        let bc = format!("If {b}, then {c}");
        let opts = [c, no];
        assert_eq!(
            mixed_formula_options(&[a, &ab, &bc], &opts, None),
            SymbolicOptionProof::Unique(0)
        );
        assert_eq!(
            mixed_formula_options(&[&ab, &bc], &opts, None),
            SymbolicOptionProof::Unresolved
        );
        let denial = "The technician did not repair the valve 712";
        assert_eq!(
            mixed_formula_options(&[&ab, &bc, c], &[a, denial], None),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            mixed_formula_conflict(&[a, &ab, &bc, no], &opts, None),
            Some(vec![0, 1, 2, 3])
        );
        let painted = "The technician painted the valve 712";
        let not_painted = "The technician did not paint the valve 712";
        assert_eq!(
            mixed_formula_options(&[c, painted, not_painted], &opts, None),
            SymbolicOptionProof::Unique(0)
        );
    }

    #[test]
    fn causal_assertions_are_directed_and_not_inferred_from_implication() {
        let a = "The technician repaired the valve 712";
        let b = "The inspector inspected the valve 712";
        let cause = format!("{b} because {a}");
        let reverse = format!("{a} because {b}");
        let opposite = format!("not ({cause})");
        let options = [cause.as_str(), opposite.as_str()];
        assert_eq!(
            mixed_formula_options(&[&cause], &options, None),
            SymbolicOptionProof::Unique(0)
        );
        assert_eq!(
            mixed_formula_options(&[a, b], &options, None),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            mixed_formula_options(&[&reverse], &options, None),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            mixed_formula_options(&[a, &format!("If {a}, then {b}")], &options, None),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(mixed_formula_relation(&cause, b), Some(true));
        assert_eq!(
            mixed_formula_conflict(
                &[&cause, "The inspector did not inspect the valve 712"],
                &[b, "The inspector did not inspect the valve 712"],
                None
            ),
            Some(vec![0, 1])
        );
        assert!(!event_formula_claim("The inspector inspected the valve 712 on 2026-09-01 because the technician repaired the valve 712 on 2026-09-02"));
    }
    #[test]
    fn integrity_states_are_contrary_but_not_exhaustive() {
        let event = "The technician inspected the container 649";
        let intact = "The wall of Container 649 is intact";
        let damaged = "The wall of Container 649 is damaged";
        let options = [
            format!("{event} and {intact}"),
            format!("{event} and {damaged}"),
        ];
        let opts: Vec<_> = options.iter().map(String::as_str).collect();
        assert_eq!(
            mixed_formula_options(&[event, intact], &opts, None),
            SymbolicOptionProof::Unique(0)
        );
        assert_eq!(
            mixed_formula_options(&[event, damaged], &opts, None),
            SymbolicOptionProof::Unique(1)
        );
        assert_eq!(
            mixed_formula_options(
                &[event, "The wall of Container 649 is not damaged"],
                &opts,
                None
            ),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            mixed_formula_options(
                &[event, "The wall of Container 649 is cracked"],
                &opts,
                None
            ),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            mixed_formula_conflict(
                &[event, intact, "The wall of Container 649 is torn"],
                &opts,
                None
            ),
            Some(vec![1, 2])
        );
    }

    #[test]
    fn dated_occurrence_does_not_alias_other_days_or_undated_events() {
        let yes = "The mechanic repaired the pump 918 on 2026-08-17";
        let no = "The mechanic did not repair the pump 918 on 2026-08-17";
        let opts = [yes, no];
        let past = "The pump 918 was not repaired by the mechanic on 2026-08-16.";
        let observation = "The pump 918 was repaired by the mechanic on 2026-08-17.";
        assert_eq!(
            mixed_formula_options(&[observation, past], &opts, None),
            SymbolicOptionProof::Unique(0)
        );
        assert_eq!(
            mixed_formula_options(&[past], &opts, None),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            mixed_formula_options(&["The pump 918 was repaired by the mechanic."], &opts, None),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            mixed_formula_conflict(&[observation, no], &opts, None),
            Some(vec![0, 1])
        );
        assert!(!mixed_formula_temporal_scope(
            &[observation],
            &opts,
            Some("2026-08-16T23:59:59Z")
        ));
        assert!(!mixed_formula_temporal_scope(&[observation], &opts, None));
        assert!(mixed_formula_temporal_scope(
            &[observation],
            &opts,
            Some("2026-08-17T00:00:00Z")
        ));
        assert!(parse_event("The pump 918 was repaired by the mechanic on 2026-02-29.").is_none());
    }

    #[test]
    fn negative_mentions_cannot_disappear_from_reference_resolution() {
        let one = "The mechanic repaired the pump 918.";
        let two = "The mechanic did not repair the pump 919.";
        let reftext = "The technician inspected the same pump.";
        let claim = "The technician inspected the pump 918";
        assert_eq!(
            mixed_formula_relation(&format!("{one} {reftext}"), claim),
            Some(true)
        );
        assert_eq!(
            mixed_formula_relation(&format!("{one} {two} {reftext}"), claim),
            None
        );
    }
    #[test]
    fn natural_event_property_composition_retains_roles() {
        let yes = "The curator inspected the case 741";
        let no = "The curator did not inspect the case 741";
        let open = "The cover of Case 741 is open";
        let closed = "The cover of Case 741 is closed";
        let options: Vec<_> = [no, yes]
            .into_iter()
            .flat_map(|event| {
                [closed, open]
                    .into_iter()
                    .map(move |state| format!("{event} and {state}"))
            })
            .collect();
        let opts: Vec<_> = options.iter().map(String::as_str).collect();
        let passive = "The case 741 was inspected by the curator.";
        assert_eq!(
            mixed_formula_options(&[passive, open], &opts, Some("Case 741")),
            SymbolicOptionProof::Unique(3)
        );
        assert_eq!(
            mixed_formula_options(&["The case 741 inspected the curator.", open], &opts, None),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            mixed_formula_options(&[passive], &opts, None),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            mixed_formula_conflict(&[passive, no, open], &opts, None),
            Some(vec![0, 1])
        );
        let doc = format!("{passive} {open}.");
        assert_eq!(mixed_formula_relation(&doc, opts[3]), Some(true));
        assert_eq!(mixed_formula_relation(passive, opts[3]), None);
    }
    const A: &str = "The cover of Drum 672 is closed";
    const B: &str = "The volume of Drum 672 is at least 8 liters";
    fn options() -> Vec<String> {
        [false, true]
            .into_iter()
            .flat_map(|x| {
                [false, true].into_iter().map(move |y| {
                    format!(
                        "{}({A}) and {}({B})",
                        if x { "" } else { "not " },
                        if y { "" } else { "not " }
                    )
                })
            })
            .collect()
    }
    #[test]
    fn mixed_worlds_and_unknowns() {
        let opts = options();
        let opts: Vec<_> = opts.iter().map(String::as_str).collect();
        let high = "The volume of Drum 672 is 12 liters.";
        assert_eq!(
            mixed_formula_options(&[A, high], &opts, Some("Drum 672")),
            SymbolicOptionProof::Unique(3)
        );
        assert_eq!(
            mixed_formula_options(&[A], &opts, None),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            mixed_formula_options(&[A, high], &opts, Some("Drum 673")),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            mixed_formula_options(
                &[A, "Possibly the volume of Drum 672 is 12 liters."],
                &opts,
                None
            ),
            SymbolicOptionProof::Unresolved
        );
    }
    #[test]
    fn disjunction_and_numeric_conflict() {
        let opts = options();
        let opts: Vec<_> = opts.iter().map(String::as_str).collect();
        let either = format!("({A}) or ({B})");
        let low = "The volume of Drum 672 is 6 liters.";
        assert_eq!(
            mixed_formula_options(&[&either, low], &opts, None),
            SymbolicOptionProof::Unique(2)
        );
        assert_eq!(
            mixed_formula_conflict(
                &[
                    A,
                    "The volume of Drum 672 is 12 liters.",
                    "The volume of Drum 672 is 13 liters."
                ],
                &opts,
                None
            ),
            Some(vec![1, 2])
        );
    }
    #[test]
    fn same_document_and_individual_attribution() {
        let doc = format!("{A}. The volume of Drum 672 is 12 liters.");
        let opts = options();
        assert_eq!(mixed_formula_relation(&doc, &opts[3]), Some(true));
        assert_eq!(mixed_formula_relation(A, &opts[3]), None);
        assert_eq!(mixed_formula_relation(A, &opts[0]), Some(false));
    }

    #[test]
    fn cardinality_implication_and_missing_antecedent() {
        let c = "The temperature of Drum 672 is at least 30 C";
        let options: Vec<_> = (0..=3)
            .map(|i| format!("exactly {i} of ({A}), ({B}), ({c})"))
            .collect();
        let opts: Vec<_> = options.iter().map(String::as_str).collect();
        let rule = format!("if ({A}), then ({B})");
        let cold = "The temperature of Drum 672 is 25 C.";
        assert_eq!(
            mixed_formula_options(&[A, &rule, cold], &opts, None),
            SymbolicOptionProof::Unique(2)
        );
        assert_eq!(
            mixed_formula_options(&[&rule, B, cold], &opts, None),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            mixed_formula_options(
                &[A, &rule, "The volume of Drum 672 is 6 liters."],
                &opts,
                None
            ),
            SymbolicOptionProof::Unresolved
        );
        assert!(mixed_formula_conflict(
            &[A, &rule, "The volume of Drum 672 is 6 liters."],
            &opts,
            None
        )
        .is_some());
        assert_eq!(
            mixed_formula_options(&[A, B, c], &opts[..3], None),
            SymbolicOptionProof::Unresolved
        );
        let repeated = format!("exactly 1 of ({A}), ({B}), ({A})");
        assert_eq!(
            mixed_formula_options(&[A, B], &[&repeated, opts[2]], None),
            SymbolicOptionProof::Unresolved
        );
    }

    #[test]
    fn complementary_bounds_prove_a_joint_predicate() {
        let b = "The volume of Drum 672 is at least 8 liters and below 15 liters";
        let claim = format!("({A}) and ({b})");
        let opposite = format!("not ({claim})");
        let opts = [claim.as_str(), opposite.as_str()];
        let lower = "The volume of Drum 672 is at least 8 liters.";
        let upper = "The volume of Drum 672 is below 15 liters.";
        assert_eq!(
            mixed_formula_options(&[A, lower, upper], &opts, None),
            SymbolicOptionProof::Unique(0)
        );
        assert_eq!(
            mixed_formula_options(&[A, lower], &opts, None),
            SymbolicOptionProof::Unresolved
        );
    }
}
