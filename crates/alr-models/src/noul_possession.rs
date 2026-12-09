//! Bounded reasoning over explicitly identified possession predicates.
//!
//! A nominal object is an opaque atom. Neither antonyms nor overlapping
//! vocabulary imply negation. Enumerate the small set of possible worlds to
//! establish a unique option, preserving unknowns and competing assertions.

use super::{clause_facts, has_epistemic_uncertainty, has_normative_condition};
use crate::quantity::SymbolicOptionProof;
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Connective {
    All,
    Any,
}

#[derive(Clone, PartialEq, Eq)]
struct Literal {
    atom: String,
    positive: bool,
}

struct Proposition<'a> {
    subject: &'a [&'a str],
    connective: Connective,
    literals: Vec<Literal>,
}

fn canonical_id(word: &str) -> bool {
    !word.is_empty()
        && word.bytes().all(|b| b.is_ascii_digit())
        && (word.len() == 1 || !word.starts_with('0'))
}

fn parse_object(words: &[&str], positive: bool) -> Option<Literal> {
    let (words, positive) = match words {
        ["a" | "an", rest @ ..] => (rest, positive),
        ["no", rest @ ..] if positive => (rest, false),
        _ => (words, positive),
    };
    if !(1..=5).contains(&words.len())
        || words.iter().any(|word| {
            !word.chars().all(char::is_alphabetic)
                || matches!(
                    word.to_ascii_lowercase().as_str(),
                    "a" | "an"
                        | "the"
                        | "no"
                        | "not"
                        | "neither"
                        | "nor"
                        | "and"
                        | "or"
                        | "has"
                        | "have"
                        | "had"
                        | "does"
                        | "did"
                        | "is"
                        | "are"
                        | "was"
                        | "were"
                        | "been"
                        | "being"
                        | "will"
                        | "would"
                        | "must"
                        | "shall"
                        | "should"
                        | "may"
                        | "might"
                        | "could"
                        | "can"
                        | "if"
                        | "when"
                        | "whenever"
                        | "unless"
                        | "only"
                        | "except"
                        | "that"
                        | "which"
                        | "who"
                        | "whose"
                        | "of"
                        | "in"
                        | "on"
                        | "at"
                        | "with"
                        | "without"
                        | "from"
                        | "for"
                        | "by"
                        | "to"
                        | "some"
                        | "every"
                        | "all"
                        | "any"
                )
        })
    {
        return None;
    }
    Some(Literal {
        atom: words.join(" ").to_lowercase(),
        positive,
    })
}

fn surface(text: &str) -> Option<Vec<&str>> {
    let text = text.trim();
    let text = text.strip_suffix('.').unwrap_or(text).trim();
    if text.len() > 1024
        || !text
            .chars()
            .all(|c| c.is_alphanumeric() || c.is_whitespace())
    {
        return None;
    }
    let facts = clause_facts(text);
    if facts.modality != "asserted"
        || facts.temporal != "unspecified"
        || facts.source.is_some()
        || facts.correction
        || facts.has_anaphor
        || has_epistemic_uncertainty(text)
    {
        return None;
    }
    Some(text.split_whitespace().collect())
}

fn parse<'a>(words: &'a [&'a str]) -> Option<Proposition<'a>> {
    let words = match words {
        ["The" | "the", rest @ ..] => rest,
        _ => words,
    };
    let id = words.iter().position(|word| canonical_id(word))?;
    if !(1..=4).contains(&id)
        || words[..id].iter().any(|word| {
            !word.chars().all(char::is_alphabetic)
                || matches!(
                    word.to_ascii_lowercase().as_str(),
                    "if" | "when"
                        | "suppose"
                        | "has"
                        | "have"
                        | "not"
                        | "and"
                        | "or"
                        | "no"
                        | "all"
                        | "every"
                        | "some"
                        | "any"
                        | "each"
                        | "both"
                        | "either"
                        | "neither"
                        | "a"
                        | "an"
                        | "the"
                        | "only"
                        | "at"
                        | "least"
                        | "most"
                        | "of"
                        | "except"
                        | "without"
                        | "with"
                )
        })
    {
        return None;
    }
    let subject = &words[..=id];
    let (rest, positive) = match &words[id + 1..] {
        ["has", rest @ ..] => (rest, true),
        ["does", "not", "have", rest @ ..] => (rest, false),
        _ => return None,
    };
    let (rest, connective, positive, separator) = match rest {
        ["neither", rest @ ..] if positive => (rest, Connective::All, false, "nor"),
        _ if rest.contains(&"or") && !rest.contains(&"and") => {
            (rest, Connective::Any, positive, "or")
        }
        _ if !rest.contains(&"or") => (rest, Connective::All, positive, "and"),
        _ => return None,
    };
    // An outer verbal negation over coordinated objects has ambiguous scope.
    if !positive && separator != "nor" && rest.contains(&separator) {
        return None;
    }
    // A leading "no" can scope coordinated bare nouns. Require explicit
    // determiners on every segment instead of choosing a convenient reading.
    if positive
        && rest.first() == Some(&"no")
        && rest.contains(&separator)
        && rest
            .split(|word| *word == separator)
            .any(|part| !matches!(part.first(), Some(&("a" | "an" | "no"))))
    {
        return None;
    }
    let mut literals = Vec::new();
    for part in rest.split(|word| *word == separator) {
        // Bare past-participle predicates can be present-perfect verbs rather
        // than objects. Do not infer nominalization from that construction.
        if positive
            && part.first().is_some_and(|word| {
                word.ends_with("ed")
                    || matches!(*word, "done" | "gone" | "seen" | "taken" | "made" | "had")
            })
        {
            return None;
        }
        let literal = parse_object(part, positive)?;
        if literals
            .iter()
            .any(|prior: &Literal| prior.atom == literal.atom)
        {
            return None;
        }
        literals.push(literal);
    }
    if !(1..=8).contains(&literals.len()) || (separator == "nor" && literals.len() < 2) {
        return None;
    }
    Some(Proposition {
        subject,
        connective,
        literals,
    })
}

fn known_non_observation(record: &str) -> bool {
    // Never discard a later independent assertion along with a rule or a
    // hypothetical prefix. Unsupported multi-sentence records fail closed.
    let trimmed = record.trim().trim_end_matches(['.', '?', '!']);
    if trimmed.len() > 1024 || trimmed.contains(['.', ';', '\n']) {
        return false;
    }
    let first = trimmed
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let facts = clause_facts(record);
    let coordinated = facts
        .tokens
        .iter()
        .any(|word| matches!(word.as_str(), "and" | "but" | "or" | "then"));
    // A single nonfactual sentence may be safely ignored, but a mixed or
    // coordinated statement may carry a separate assertion. In that case
    // the entire proof remains unresolved rather than hiding opposition.
    if coordinated {
        return false;
    }
    if matches!(
        first.as_str(),
        "if" | "suppose" | "assuming" | "unless" | "imagine"
    ) {
        return true;
    }
    if trimmed.contains(',') {
        return false;
    }
    if facts.modality == "interrogative" {
        return matches!(
            first.as_str(),
            "does" | "do" | "is" | "are" | "has" | "have" | "can" | "could" | "what" | "whether"
        );
    }
    facts.modality == "normative_rule" && has_normative_condition(record)
}

fn atom_inventory<'a>(
    propositions: impl Iterator<Item = &'a Proposition<'a>>,
) -> Option<Vec<String>> {
    let atoms: BTreeSet<_> = propositions
        .flat_map(|p| p.literals.iter().map(|l| l.atom.clone()))
        .collect();
    let atoms: Vec<_> = atoms.into_iter().collect();
    if atoms.len() > 8 {
        return None;
    }
    // Do not assert independence for lexical variants of the same object.
    // This guard rejects potential aliases rather than merging their meanings.
    for (i, a) in atoms.iter().enumerate() {
        let a = a.split_whitespace().last()?;
        for b in &atoms[i + 1..] {
            let b = b.split_whitespace().last()?;
            if a == b
                || a.trim_end_matches('s') == b.trim_end_matches('s')
                || a.strip_suffix("es") == Some(b)
                || b.strip_suffix("es") == Some(a)
            {
                return None;
            }
        }
    }
    Some(atoms)
}

fn evaluates(p: &Proposition<'_>, atoms: &[String], world: usize) -> bool {
    let mut values = p.literals.iter().map(|literal| {
        let index = atoms
            .binary_search(&literal.atom)
            .expect("complete atom inventory");
        ((world >> index) & 1 != 0) == literal.positive
    });
    match p.connective {
        Connective::All => values.all(|value| value),
        Connective::Any => values.any(|value| value),
    }
}

/// This grammar is a factual alternative inventory, not a general intent
/// classifier. Every feasible world must select the same single alternative.
/// A policy or question does not constrain any world. A foreign explicit ID
/// cannot supply facts for the target. An unparsed asserted record is never
/// silently dropped from a proof.
pub(crate) fn atomic_possession_inventory(options: &[&str]) -> bool {
    let [left, right] = options else {
        return false;
    };
    let (Some(left_words), Some(right_words)) = (surface(left), surface(right)) else {
        return false;
    };
    let (Some(a), Some(b)) = (parse(&left_words), parse(&right_words)) else {
        return false;
    };
    a.subject == b.subject
        && a.literals.len() == 1
        && b.literals.len() == 1
        && a.literals[0].atom == b.literals[0].atom
        && a.literals[0].positive != b.literals[0].positive
}

/// A single possession dimension has an explicit entity and opaque nominal
/// property. Expose its identity without making any observation about truth.
pub(crate) fn atomic_possession_identity(options: &[&str]) -> Option<(String, String)> {
    if !atomic_possession_inventory(options) {
        return None;
    }
    let words = surface(options[0])?;
    let proposition = parse(&words)?;
    Some((
        proposition.subject.join(" ").to_lowercase(),
        proposition.literals.first()?.atom.clone(),
    ))
}

fn canonical_numeric_subject<'a>(subject: &'a [&'a str]) -> Option<(&'a [&'a str], &'a str)> {
    let (id, prefix) = subject.split_last()?;
    (!prefix.is_empty()
        && !id.is_empty()
        && !id.starts_with('0')
        && id.bytes().all(|b| b.is_ascii_digit()))
    .then_some((prefix, *id))
}

/// Return only records that explicitly assert opposite values for the same
/// property of the same canonical entity. This classifies a conflict; it does
/// not decide which assertion is true. Temporal overlap and trust eligibility
/// remain the caller's responsibility.
pub(crate) fn possession_conflict_indices(
    records: &[&str],
    options: &[&str],
) -> Option<Vec<usize>> {
    if !(2..=32).contains(&records.len()) || !(2..=8).contains(&options.len()) {
        return None;
    }
    let option_words: Vec<_> = options
        .iter()
        .map(|text| surface(text))
        .collect::<Option<_>>()?;
    let parsed_options: Vec<_> = option_words
        .iter()
        .map(|words| parse(words))
        .collect::<Option<_>>()?;
    let subject = parsed_options.first()?.subject;
    if parsed_options.iter().any(|p| p.subject != subject) {
        return None;
    }
    if !atomic_possession_inventory(options)
        && !compound_possession_inventory(options, &subject.join(" "))
    {
        return None;
    }
    let record_words: Vec<_> = records.iter().map(|record| surface(record)).collect();
    let mut observed = Vec::new();
    for (index, (record, words)) in records.iter().zip(&record_words).enumerate() {
        if known_non_observation(record) {
            continue;
        }
        let proposition = parse(words.as_ref()?)?;
        if proposition.subject != subject {
            let (Some((expected_kind, expected_id)), Some((actual_kind, actual_id))) = (
                canonical_numeric_subject(subject),
                canonical_numeric_subject(proposition.subject),
            ) else {
                return None;
            };
            if expected_kind == actual_kind && expected_id != actual_id {
                continue;
            }
            return None;
        }
        observed.push((index, proposition));
    }
    if observed.len() < 2
        || atom_inventory(parsed_options.iter().chain(observed.iter().map(|(_, p)| p))).is_none()
    {
        return None;
    }
    let mut conflict = BTreeSet::new();
    for i in 0..observed.len() {
        for j in i + 1..observed.len() {
            let a = &observed[i].1;
            let b = &observed[j].1;
            if a.literals.len() == 1
                && b.literals.len() == 1
                && a.literals[0].atom == b.literals[0].atom
                && a.literals[0].positive != b.literals[0].positive
            {
                conflict.insert(observed[i].0);
                conflict.insert(observed[j].0);
            }
        }
    }
    (conflict.len() >= 2).then(|| conflict.into_iter().collect())
}

/// Admit only non-overlapping, exhaustive compound inventories. This checks
/// the option semantics independently of observations and their labels.
pub(crate) fn compound_possession_inventory(options: &[&str], subject: &str) -> bool {
    if !(2..=8).contains(&options.len()) || subject.len() > 128 {
        return false;
    }
    let Some(words) = options
        .iter()
        .map(|s| surface(s))
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    let Some(parsed) = words.iter().map(|w| parse(w)).collect::<Option<Vec<_>>>() else {
        return false;
    };
    let subject = subject
        .trim()
        .strip_prefix("The ")
        .unwrap_or(subject.trim());
    if parsed
        .iter()
        .any(|p| !p.subject.join(" ").eq_ignore_ascii_case(subject))
    {
        return false;
    }
    let Some(atoms) = atom_inventory(parsed.iter()) else {
        return false;
    };
    if atoms.len() < 2 {
        return false;
    }
    let mut reached = BTreeSet::new();
    for world in 0..(1 << atoms.len()) {
        let mut matched = parsed
            .iter()
            .enumerate()
            .filter(|(_, p)| evaluates(p, &atoms, world));
        let Some((index, _)) = matched.next() else {
            return false;
        };
        if matched.next().is_some() {
            return false;
        }
        reached.insert(index);
    }
    reached.len() == options.len()
}

#[cfg(test)]
#[test]
fn compound_inventory_requires_exhaustiveness_and_subject_binding() {
    let partition = [
        "Crate 91 has a seal and a label",
        "Crate 91 has a seal and no label",
        "Crate 91 has no seal",
    ];
    assert!(compound_possession_inventory(&partition, "Crate 91"));
    assert!(!compound_possession_inventory(&partition, "Crate 92"));
    assert!(!compound_possession_inventory(&partition[..2], "Crate 91"));
    let overlapping = ["Crate 91 has a seal or a label", "Crate 91 has a seal"];
    assert!(!compound_possession_inventory(&overlapping, "Crate 91"));
}

pub(crate) fn possession_options(records: &[&str], options: &[&str]) -> SymbolicOptionProof {
    use SymbolicOptionProof::*;
    if !(2..=10).contains(&options.len()) {
        return NotApplicable;
    }

    let Some(option_words) = options
        .iter()
        .map(|s| surface(s))
        .collect::<Option<Vec<_>>>()
    else {
        return NotApplicable;
    };
    let Some(options) = option_words
        .iter()
        .map(|w| parse(w))
        .collect::<Option<Vec<_>>>()
    else {
        return NotApplicable;
    };
    let subject = options[0].subject;
    if options.iter().any(|p| p.subject != subject) {
        return NotApplicable;
    }
    if !(1..=8).contains(&records.len()) || records.iter().any(|r| r.len() > 1024) {
        return Unresolved;
    }
    let record_words: Vec<_> = records.iter().map(|r| surface(r)).collect();
    let mut observed = Vec::new();
    for (record, words) in records.iter().zip(&record_words) {
        if known_non_observation(record) {
            continue;
        }
        let Some(p) = words.as_ref().and_then(|w| parse(w)) else {
            return Unresolved;
        };
        if p.subject != subject {
            // Only different canonical numeric IDs on the same subject kind
            // establish a safely independent record.
            if p.subject[..p.subject.len() - 1] == subject[..subject.len() - 1] {
                continue;
            }
            return Unresolved;
        }
        observed.push(p);
    }
    if observed.is_empty() {
        return Unresolved;
    }
    let Some(atoms) = atom_inventory(options.iter().chain(&observed)) else {
        return Unresolved;
    };
    let mut winner = None;
    for world in 0..(1 << atoms.len()) {
        if !observed.iter().all(|p| evaluates(p, &atoms, world)) {
            continue;
        }
        let mut selected = options
            .iter()
            .enumerate()
            .filter(|(_, p)| evaluates(p, &atoms, world));
        let Some((index, _)) = selected.next() else {
            return Unresolved;
        };
        if selected.next().is_some() || winner.is_some_and(|prior| prior != index) {
            return Unresolved;
        }
        winner = Some(index);
    }
    winner.map_or(Unresolved, Unique)
}

/// Record-level attribution uses the same truth conditions as the full claim.
/// A necessary conjunct is a contextual premise unless the record alone
/// entails the claim. Do not turn partial support into a full citation proof.
pub(crate) fn possession_option_relation(record: &str, claim: &str) -> Option<bool> {
    if known_non_observation(record) {
        return None;
    }
    let record_words = surface(record)?;
    let claim_words = surface(claim)?;
    let a = parse(&record_words)?;
    let b = parse(&claim_words)?;
    if a.subject != b.subject {
        return None;
    }
    let atoms = atom_inventory([&a, &b].into_iter())?;
    let worlds: Vec<_> = (0..(1 << atoms.len()))
        .filter(|&w| evaluates(&a, &atoms, w))
        .collect();
    if worlds.is_empty() {
        return None;
    }
    if worlds.iter().all(|&w| evaluates(&b, &atoms, w)) {
        return Some(true);
    }
    if worlds.iter().all(|&w| !evaluates(&b, &atoms, w)) {
        return Some(false);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use SymbolicOptionProof::*;

    #[test]
    fn compound_citation_requires_whole_claim_entailment() {
        let claim = "Cabinet 31 has a latch and no seal";
        assert_eq!(
            possession_option_relation("Cabinet 31 has a latch", claim),
            None
        );
        assert_eq!(
            possession_option_relation("Cabinet 31 has no seal", claim),
            None
        );
        assert_eq!(
            possession_option_relation("Cabinet 31 has a latch and no seal", claim),
            Some(true)
        );
        assert_eq!(
            possession_option_relation("Cabinet 31 has a seal", claim),
            Some(false)
        );
        assert_eq!(
            possession_option_relation("Cabinet 31 has a latch or a seal", claim),
            None
        );
    }

    #[test]
    fn cross_record_conflicts_require_same_property_and_canonical_entity() {
        let options = [
            "Sled 391 has a runner and a strap",
            "Sled 391 has a runner and no strap",
            "Sled 391 has no runner",
        ];
        assert_eq!(
            possession_conflict_indices(
                &["Sled 391 has a runner", "Sled 391 has no runner"],
                &options,
            ),
            Some(vec![0, 1])
        );
        assert!(possession_conflict_indices(
            &["Sled 391 has a runner", "Sled 392 has no runner"],
            &options,
        )
        .is_none());
        assert!(possession_conflict_indices(
            &["Sled 391 has a runner", "Sled 0391 has no runner"],
            &options,
        )
        .is_none());
        assert!(possession_conflict_indices(
            &["Sled 391 has a runner", "Sled 391 may have no runner"],
            &options,
        )
        .is_none());
        assert!(possession_conflict_indices(
            &["Sled 391 has a runner", "Sled 391 has a strap"],
            &options,
        )
        .is_none());
    }

    #[test]
    fn atomic_inventory_and_alias_guards() {
        let choices = ["Module 82 has a fuse", "Module 82 has no fuse"];
        assert!(atomic_possession_inventory(&choices));
        assert!(!atomic_possession_inventory(&[
            "Module 82 has a fuse",
            "Module 82 has a relay"
        ]));
        assert!(!atomic_possession_inventory(&[
            "No module 82 has a fuse",
            "No module 82 has no fuse"
        ]));
        for records in [
            vec!["Module 82 has a fuse.", "Module 82 has no fuses."],
            vec!["Module 82 has a red fuse.", "Module 82 has no fuse."],
            vec![
                "Module 82 has a fuse.",
                "When inspected, Module 82 has no fuse.",
            ],
        ] {
            assert_eq!(possession_options(&records, &choices), Unresolved);
        }
    }

    #[test]
    fn explicit_possession_requires_a_unique_world_invariant() {
        let choices = [
            "Module 82 has a fuse and a relay",
            "Module 82 has a fuse and no relay",
            "Module 82 has no fuse",
        ];
        for (records, expected) in [
            (
                vec!["Module 82 has a fuse.", "Module 82 has a relay."],
                Unique(0),
            ),
            (vec!["Module 82 has a fuse and no relay."], Unique(1)),
            (vec!["Module 82 does not have a fuse."], Unique(2)),
            (vec!["Module 82 has a fuse."], Unresolved),
            (
                vec!["Module 82 has a fuse.", "Module 82 has no fuse."],
                Unresolved,
            ),
            (
                vec!["Module 83 has a fuse.", "Module 82 has a relay."],
                Unresolved,
            ),
            (
                vec!["Module 82 has a fuse.", "Module 82 may have a relay."],
                Unresolved,
            ),
            (
                vec![
                    "Module 82 has a fuse.",
                    "Module 82 has no fuse but may have a relay.",
                ],
                Unresolved,
            ),
            (vec!["If Module 82 has a fuse, inspect it."], Unresolved),
            (
                vec![
                    "Module 82 has a fuse.",
                    "Module 82 has a relay.",
                    "If Module 82 has a fuse, inspect it.",
                ],
                Unique(0),
            ),
        ] {
            assert_eq!(
                possession_options(&records, &choices),
                expected,
                "{records:?}"
            );
        }
    }

    #[test]
    fn possession_disjunction_is_not_an_individual_assertion() {
        let choices = [
            "Module 82 has a fuse or a relay",
            "Module 82 has neither a fuse nor a relay",
        ];
        assert_eq!(
            possession_options(&["Module 82 has a fuse."], &choices),
            Unique(0)
        );
        assert_eq!(
            possession_options(
                &["Module 82 has no fuse.", "Module 82 has no relay."],
                &choices
            ),
            Unique(1)
        );
        assert_eq!(
            possession_options(&["Module 82 has no fuse."], &choices),
            Unresolved
        );
        assert_eq!(
            possession_options(
                &["Module 82 has a fuse or a relay."],
                &["Module 82 has a fuse", "Module 82 has no fuse"]
            ),
            Unresolved
        );
        assert_eq!(
            possession_option_relation("Module 82 has a fuse.", choices[0]),
            Some(true)
        );
        assert_eq!(
            possession_option_relation("Module 83 has a fuse.", choices[0]),
            None
        );
        assert_eq!(
            possession_option_relation("Module 82 has no fuse or relay.", choices[0]),
            None
        );
    }
}
