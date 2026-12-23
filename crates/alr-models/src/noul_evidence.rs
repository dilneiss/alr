//! Typed evidence for `Noul` (V8.7).
//!
//! V8.6 answered a `Noul` proposition by scoring lexical overlap between the
//! question and the whole state. That cannot represent a contradiction: a text
//! containing "the address was wrong; the customer confirms the address is
//! correct" has a fragment that supports the proposition, so the sum came out
//! affirmative even though the state never settles the question.
//!
//! This module keeps the four states the wire format needs — TRUE, FALSE,
//! UNKNOWN, CONFLICTING_EVIDENCE — and the evidence that produced them:
//!
//! ```text
//! clause -> (support | contradict | neutral)
//!        x entity tokens of the proposition
//!        x negation scope
//!        x antonym polarity
//!        x source attribution
//!        x temporal scope
//!        x modality (asserted / quoted / hypothetical)
//! ```
//!
//! It is deliberately bounded: no theorem prover, no world model, no open
//! relation extraction. A clause counts as being *about* the proposition only
//! when it covers most of the proposition's content tokens, so a statement about
//! a different entity cannot manufacture a contradiction. Negation is scoped
//! lexically with a small window that stops at conjunctions, and explicit
//! corrections or time markers resolve an apparent conflict instead of reporting
//! one.
//!
//! Everything here is deterministic and free of I/O; the runtime uses the same
//! implementation for REST, MCP and native calls.

use crate::intent_representation::fold_text;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::{cell::RefCell, collections::HashMap, ops::Range, sync::Arc};

#[path = "noul_comparison.rs"]
mod comparison;
#[path = "noul_event_frames.rs"]
mod event_frames;
pub(crate) use comparison::{
    comparison_certificate, comparison_claim, comparison_conflict, comparison_options,
    comparison_relation,
};
#[path = "noul_mixed_formula.rs"]
mod mixed_formula;
#[path = "noul_possession.rs"]
mod possession;
pub(crate) use mixed_formula::{
    event_formula_claim, mixed_formula_checked_inventory, mixed_formula_conflict,
    mixed_formula_options, mixed_formula_relation, mixed_formula_temporal_scope,
};
pub(crate) use possession::{
    atomic_possession_identity, atomic_possession_inventory, compound_possession_inventory,
    possession_conflict_indices, possession_option_relation, possession_options,
};

/// Tokens that negate the predicate they scope.
const NEGATIONS: &[&str] = &[
    "not", "no", "never", "none", "nothing", "neither", "nor", "without", "cannot", "cant", "dont",
    "doesnt", "didnt", "isnt", "wasnt", "arent", "werent", "wont", "hadnt", "hasnt", "havent",
    "nao", "nunca", "jamais", "nem", "nenhum", "nenhuma", "tampouco", "sem",
];

/// Tokens that end a negation's scope.
const SCOPE_BOUNDARIES: &[&str] = &[
    "and", "but", "or", "so", "then", "mas", "porem", "contudo", "entao",
];

/// Antonym pairs that flip a clause's polarity without an explicit negation.
pub(crate) const ANTONYMS: &[(&str, &str)] = &[
    ("wrong", "correct"),
    ("incorrect", "correct"),
    ("right", "wrong"),
    ("safe", "unsafe"),
    ("safe", "dangerous"),
    ("secure", "insecure"),
    ("approved", "rejected"),
    ("approved", "denied"),
    ("accepted", "rejected"),
    ("delivered", "undelivered"),
    ("delivered", "missing"),
    ("paid", "unpaid"),
    ("present", "absent"),
    ("active", "inactive"),
    ("enabled", "disabled"),
    ("working", "broken"),
    ("open", "closed"),
    ("success", "failure"),
    ("succeeded", "failed"),
    ("valid", "invalid"),
    ("available", "unavailable"),
    ("complete", "incomplete"),
    ("resolved", "unresolved"),
    ("increase", "decrease"),
    ("fast", "slow"),
    ("certo", "errado"),
    ("correta", "errada"),
    ("correto", "errado"),
    ("aprovado", "rejeitado"),
    ("aprovada", "rejeitada"),
    ("entregue", "extraviado"),
    ("pago", "pendente"),
    ("ativo", "inativo"),
    ("aberto", "fechado"),
    ("funcionando", "quebrado"),
    ("sucesso", "falha"),
    ("valido", "invalido"),
    ("disponivel", "indisponivel"),
    ("completo", "incompleto"),
    ("resolvido", "pendente"),
];

/// Reporting verbs whose preceding tokens name the source of a claim.
const REPORTING_VERBS: &[&str] = &[
    "says",
    "said",
    "reports",
    "reported",
    "confirms",
    "confirmed",
    "claims",
    "claimed",
    "states",
    "stated",
    "wrote",
    "writes",
    "tells",
    "told",
    "notes",
    "noted",
    "explains",
    "explained",
    "afirma",
    "afirmou",
    "diz",
    "disse",
    "confirma",
    "confirmou",
    "informa",
    "informou",
    "relata",
    "relatou",
    "alega",
    "alegou",
    "nega",
    "negou",
    "escreveu",
    "escreve",
    "declara",
    "declarou",
    "garante",
    "garantiu",
];

fn is_question_reporting_verb(word: &str) -> bool {
    matches!(
        word,
        "ask"
            | "asks"
            | "asked"
            | "questioned"
            | "pergunta"
            | "perguntou"
            | "questiona"
            | "questionou"
    )
}

/// Recognize a bounded embedded question in already case/accent-folded text.
/// An ordinary request ("asked for a receipt") is not a reporting frame.
/// Keep the question's complement together rather than promoting its parts.
pub(crate) fn has_reported_question(folded: &str) -> bool {
    let mut words = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    // The first token cannot by itself establish a reporting subject.
    words.next();
    while let Some(word) = words.next() {
        if is_question_reporting_verb(word) {
            let mut lookahead = words.clone();
            let is_complement = |w: &str| {
                matches!(
                    w,
                    "whether" | "if" | "how" | "why" | "what" | "se" | "como" | "qual" | "quais"
                )
            };
            if let Some(next) = lookahead.next() {
                if is_complement(next) {
                    return true;
                }
                if matches!(next, "him" | "her" | "them" | "me" | "us")
                    && lookahead.next().is_some_and(is_complement)
                {
                    return true;
                }
                if matches!(next, "the" | "a" | "o" | "ao")
                    && lookahead.next().is_some()
                    && lookahead.next().is_some_and(is_complement)
                {
                    return true;
                }
            }
        }
    }
    false
}

const TEMPORAL_PAST: &[&str] = &[
    "yesterday",
    "previously",
    "formerly",
    "earlier",
    "before",
    "ontem",
    "anteriormente",
    "antes",
    "antigamente",
];
const TEMPORAL_CURRENT: &[&str] = &[
    "now",
    "currently",
    "today",
    "presently",
    "ago",
    "hoje",
    "agora",
    "atualmente",
    "momento",
];
const TEMPORAL_FUTURE: &[&str] = &["tomorrow", "later", "soon", "amanha", "depois", "futuro"];

const ANAPHORS: &[&str] = &[
    "it", "they", "this", "that", "these", "those", "ele", "ela", "eles", "elas", "isso", "isto",
];

const CORRECTION_MARKERS: &[&str] = &[
    "actually",
    "correction",
    "in fact",
    "on second thought",
    "na verdade",
    "correcao",
    "retifico",
    "melhor dizendo",
    "ou melhor",
    "i was wrong",
    "eu estava errado",
];

const CONDITIONAL_PREFIXES: &[&str] = &["if ", "se ", "caso ", "unless ", "a menos que "];

/// A normative rule describes what should happen under a condition, not an
/// observation that the condition occurred. Require both a normative verb and
/// a following conditional connective; a historical `when` alone is factual.
pub(crate) fn has_normative_condition(text: &str) -> bool {
    let tokens = tokens_of(text);
    let mut normative = false;
    for token in &tokens {
        if matches!(
            token.as_str(),
            "require"
                | "requires"
                | "required"
                | "must"
                | "shall"
                | "should"
                | "exige"
                | "exigem"
                | "exigir"
                | "deve"
                | "devem"
                | "devera"
                | "determina"
                | "determinam"
        ) {
            normative = true;
        } else if normative
            && matches!(
                token.as_str(),
                "if" | "unless" | "when" | "whenever" | "se" | "caso" | "quando"
            )
        {
            return true;
        }
    }
    false
}

/// Words that never identify what a proposition is about.
const PROP_STOPWORDS: &[&str] = &[
    "was", "were", "is", "are", "did", "does", "do", "has", "have", "had", "will", "would", "can",
    "could", "should", "shall", "may", "might", "the", "a", "an", "this", "that", "there", "it",
    "its", "of", "to", "in", "on", "for", "with", "by", "at", "from", "and", "or", "any", "some",
    "o", "os", "as", "um", "uma", "foi", "era", "e", "esta", "estao", "ja", "ter", "tem", "tinha",
    "ser", "sido", "pelo", "pela", "que", "qual", "quais", "como", "se", "do", "da", "dos", "das",
    "no", "na", "nos", "nas", "por", "para", "com", "houve", "existe",
];

const DETERMINERS: &[&str] = &[
    "the",
    "a",
    "an",
    "o",
    "os",
    "as",
    "um",
    "uma",
    "according",
    "to",
    "segundo",
    "de",
    "do",
    "da",
];

/// Connectors that start a new clause. Deliberately excludes "and"/"while",
/// which usually continue the same statement.
const CONTRAST_CONNECTORS: &[&str] = &[
    "but",
    "however",
    "yet",
    "whereas",
    "although",
    "mas",
    "porem",
    "contudo",
    "entretanto",
    "embora",
];

/// One clause's contribution to the proposition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceItem {
    pub clause: String,
    /// `"supports"`, `"contradicts"` or `"neutral"`.
    pub role: String,
    /// Proposition tokens the clause covers.
    pub matched: Vec<String>,
    /// Antonym that flipped the clause, when one did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub antonym: Option<String>,
    /// Number of negation cues that scoped a matched token.
    pub negations: usize,
    /// Reporting source ("carrier", "customer", ...), when named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// `"past"`, `"current"`, `"future"` or `"unspecified"`.
    pub temporal: String,
    /// `"asserted"`, `"quoted"`, `"conditional"` or `"hypothetical"`.
    pub modality: String,
    /// Coverage of the proposition's content tokens, in `0..=1`.
    pub coverage: f64,
}

impl EvidenceItem {
    fn new(clause: &str, role: &str) -> Self {
        Self {
            clause: clause.trim().to_string(),
            role: role.to_string(),
            matched: Vec::new(),
            antonym: None,
            negations: 0,
            source: None,
            temporal: "unspecified".to_string(),
            modality: "asserted".to_string(),
            coverage: 0.0,
        }
    }
}

/// Why the evidence is not a settled truth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    None,
    /// Two named sources disagree; neither overrides the other.
    SourceDisagreement,
    /// One statement contradicts itself without a source distinction.
    SelfContradiction,
    /// A later, explicit correction resolves the earlier claim.
    Correction,
    /// The claim changed over time; the current statement wins.
    TemporalChange,
}

/// The evidence behind a `Noul` decision, suitable for the typed API.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoulEvidence {
    pub proposition: String,
    pub proposition_tokens: Vec<String>,
    pub supporting: Vec<EvidenceItem>,
    pub contradicting: Vec<EvidenceItem>,
    /// Clauses that mention the proposition but cannot settle it (hypothetical,
    /// different entity, too little overlap).
    pub neutral: Vec<EvidenceItem>,
    pub coverage: f64,
    pub sufficient: bool,
    pub conflict: ConflictKind,
    /// Final truth when the conflict is resolved (`Correction`, `TemporalChange`).
    pub resolved: Option<bool>,
    pub reason: String,
}

impl NoulEvidence {
    /// `(evidence_state, p_true, strategy)` in the legacy vocabulary. Exactly
    /// `0.5` means no decision, as `NoulAssessment` documents.
    pub fn outcome(&self) -> (&'static str, f32, &'static str) {
        if let Some(resolved) = self.resolved {
            return if resolved {
                ("affirmative", 0.90, "noul_evidence_resolved")
            } else {
                ("negative", 0.10, "noul_evidence_resolved")
            };
        }
        if self.sufficient && self.conflict == ConflictKind::SelfContradiction {
            return ("conflicting", 0.50, "noul_evidence_conflict");
        }
        match (self.supporting.is_empty(), self.contradicting.is_empty()) {
            (false, true) if self.sufficient => ("affirmative", 0.90, "noul_typed_evidence"),
            (true, false) if self.sufficient => ("negative", 0.10, "noul_typed_evidence"),
            (false, false) if self.sufficient => ("conflicting", 0.50, "noul_evidence_conflict"),
            _ => ("insufficient", 0.50, "noul_evidence_insufficient"),
        }
    }

    pub fn supports(&self) -> &[EvidenceItem] {
        &self.supporting
    }

    pub fn contradicts(&self) -> &[EvidenceItem] {
        &self.contradicting
    }
}

fn canonical(text: &str) -> String {
    // Apostrophes are removed before folding so "can't" becomes "cant" instead
    // of two tokens ("can", "t"), which would read as a non-negated modal.
    let stripped = text.replace(['\'', '\u{2019}'], "");
    fold_text(&stripped)
}

fn tokens_of(text: &str) -> Vec<String> {
    canonical(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

/// Explicit relative-period questions select a window before polarity is
/// evaluated. Unmarked event questions retain their historical compatibility
/// contract; "was the parcel delivered?" need not mean a particular day.
pub(crate) fn explicit_state_query_window(
    text: &str,
) -> Option<crate::quantity::QuantityTimeWindow> {
    use crate::quantity::QuantityTimeWindow::*;
    let window = crate::quantity::quantity_time_window(text);
    match window {
        Current => tokens_of(text)
            .iter()
            .any(|t| {
                TEMPORAL_CURRENT.contains(&t.as_str()) && !matches!(t.as_str(), "ago" | "momento")
            })
            .then_some(Current),
        Historical | Yesterday | LastWeek | LastMonth | LastYear | Ambiguous => Some(window),
        Planned => None,
    }
}

pub(crate) fn state_time_matches(text: &str, wanted: crate::quantity::QuantityTimeWindow) -> bool {
    use crate::quantity::QuantityTimeWindow::*;
    if wanted == Ambiguous || crate::quantity::quantity_time_window(text) != wanted {
        return false;
    }
    // A past-tense assertion without a time label does not establish a
    // specifically current state. Explicit current labels can describe an
    // event that occurred earlier today.
    if wanted == Current && explicit_state_query_window(text).is_none() {
        return !tokens_of(text).iter().any(|t| {
            matches!(
                t.as_str(),
                "was" | "were" | "estava" | "estavam" | "era" | "eram"
            )
        });
    }
    true
}

/// Only a complete known present-state frame may omit its redundant current
/// marker from lexical matching. The time guard must still be applied to
/// every evidence clause before voting. Do not rewrite arbitrary queries.
pub(crate) fn current_binary_state_content(text: &str) -> Option<String> {
    if explicit_state_query_window(text) != Some(crate::quantity::QuantityTimeWindow::Current) {
        return None;
    }
    let words: Vec<_> = tokens_of(text)
        .into_iter()
        .filter(|token| {
            !matches!(
                token.as_str(),
                "now" | "currently" | "today" | "presently" | "hoje" | "agora" | "atualmente"
            )
        })
        .collect();
    binary_clause(&words)?;
    // Keep the surface form of identifiers and punctuation in the original
    // subject; the normalized tokens above only qualify the bounded frame.
    Some(
        text.split_whitespace()
            .filter(|word| {
                let tokens = tokens_of(word);
                !(tokens.len() == 1
                    && matches!(
                        tokens[0].as_str(),
                        "now"
                            | "currently"
                            | "today"
                            | "presently"
                            | "hoje"
                            | "agora"
                            | "atualmente"
                    ))
            })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn proposition_tokens(proposition: &str) -> Vec<String> {
    let tokens = tokens_of(proposition);
    let emphatic = emphatic_negation_spans(&tokens);
    tokens
        .into_iter()
        .enumerate()
        .filter(|(index, _)| !emphatic.iter().any(|span| span.contains(index)))
        .map(|(_, token)| token)
        .filter(|token| token.len() >= 2)
        .filter(|token| !PROP_STOPWORDS.contains(&token.as_str()))
        .filter(|token| !NEGATIONS.contains(&token.as_str()))
        .collect()
}

fn is_negation(token: &str) -> bool {
    NEGATIONS.contains(&token)
}

/// Every surface form in the table that is the opposite of `token`. A token may
/// have several ("errado" is the opposite of both "certo" and "correto"), and
/// the clause is scored against whichever form it actually contains.
fn antonyms_of(token: &str) -> Vec<&'static str> {
    ANTONYMS
        .iter()
        .filter_map(|(left, right)| {
            if *left == token {
                Some(*right)
            } else if *right == token {
                Some(*left)
            } else {
                None
            }
        })
        .collect()
}

// A deliberately small inventory of binary operational states already used
// by the V93 relation engine. Unlike unrestricted affix stripping, these
// pairs do not invent a complement for an arbitrary word.
const BINARY_STATES: &[(&str, &str)] = &[
    ("locked", "unlocked"),
    ("online", "offline"),
    ("enabled", "disabled"),
    ("included", "excluded"),
    ("present", "absent"),
    ("paid", "unpaid"),
    ("valid", "invalid"),
    ("active", "inactive"),
    ("open", "closed"),
    ("ativo", "inativo"),
    ("ativado", "desativado"),
    ("incluido", "excluido"),
    ("presente", "ausente"),
    ("valido", "invalido"),
    ("aberto", "fechado"),
    ("aberta", "fechada"),
    ("ativa", "inativa"),
    ("ativos", "inativos"),
    ("ativas", "inativas"),
    ("ativada", "desativada"),
    ("ativados", "desativados"),
    ("ativadas", "desativadas"),
    ("incluida", "excluida"),
    ("incluidos", "excluidos"),
    ("incluidas", "excluidas"),
    ("presentes", "ausentes"),
    ("valida", "invalida"),
    ("validos", "invalidos"),
    ("validas", "invalidas"),
    ("abertos", "fechados"),
    ("abertas", "fechadas"),
    ("ligado", "desligado"),
    ("ligada", "desligada"),
    ("ligados", "desligados"),
    ("ligadas", "desligadas"),
];

/// Portuguese power states have a closed interpretation only for a bounded
/// class of equipment. The same words can express relationships, calls,
/// connectivity or attention in ordinary prose. Require agreement and an
/// explicit equipment noun, optionally followed by a decimal identifier.
fn operational_power_scope(
    article: &str,
    subject: &[String],
    copula: &str,
    predicate: &str,
) -> bool {
    let noun = match subject {
        [noun] => noun.as_str(),
        [noun, id] if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) => noun.as_str(),
        _ => return false,
    };
    match predicate {
        "ligado" | "desligado" => {
            article == "o"
                && matches!(copula, "esta" | "permanece")
                && matches!(
                    noun,
                    "motor"
                        | "equipamento"
                        | "aparelho"
                        | "sensor"
                        | "gerador"
                        | "compressor"
                        | "ventilador"
                )
        }
        "ligada" | "desligada" => {
            article == "a"
                && matches!(copula, "esta" | "permanece")
                && matches!(noun, "maquina" | "lampada" | "bomba" | "impressora")
        }
        "ligados" | "desligados" => {
            article == "os"
                && matches!(copula, "estao" | "permanecem")
                && matches!(
                    noun,
                    "motores"
                        | "equipamentos"
                        | "aparelhos"
                        | "sensores"
                        | "geradores"
                        | "compressores"
                        | "ventiladores"
                )
        }
        "ligadas" | "desligadas" => {
            article == "as"
                && matches!(copula, "estao" | "permanecem")
                && matches!(noun, "maquinas" | "lampadas" | "bombas" | "impressoras")
        }
        _ => true,
    }
}

struct BinaryClause<'a> {
    subject: &'a [String],
    axis: usize,
    positive: bool,
    predicate: &'a str,
    negated: bool,
}

/// A bounded relational property path, not a bag of interchangeable tokens.
/// Preserve the property, relation, entity kind and canonical decimal ID in
/// their original order. Never infer aliases or strip a scope qualifier.
fn numbered_property_relation(words: &[&str]) -> Option<usize> {
    let (id, prefix) = words.split_last()?;
    if id.starts_with('0') || !id.bytes().all(|b| b.is_ascii_digit()) || id.is_empty() {
        return None;
    }
    let mut relations = prefix
        .iter()
        .enumerate()
        .filter(|(_, word)| matches!(canonical(word).as_str(), "of" | "de" | "do" | "da"));
    let (relation, _) = relations.next()?;
    if relations.next().is_some() || !(1..=2).contains(&relation) {
        return None;
    }
    let mut entity = &prefix[relation + 1..];
    if entity.first().is_some_and(|word| canonical(word) == "the") {
        entity = &entity[1..];
    }
    let nominal = |word: &&str| {
        let folded = canonical(word);
        word.chars().all(char::is_alphabetic)
            && !PROP_STOPWORDS.contains(&folded.as_str())
            && !is_negation(&folded)
            && !matches!(
                folded.as_str(),
                "all"
                    | "each"
                    | "every"
                    | "no"
                    | "only"
                    | "other"
                    | "either"
                    | "neither"
                    | "todos"
                    | "cada"
                    | "nenhum"
                    | "outro"
                    | "if"
                    | "se"
            )
    };
    ((1..=2).contains(&entity.len())
        && prefix[..relation].iter().all(nominal)
        && entity.iter().all(nominal))
    .then_some(relation)
}

fn numbered_property_scope(words: &[&str]) -> bool {
    numbered_property_relation(words).is_some()
}

/// Identity for a strictly admitted relational criterion, independent of its
/// polarity, numeric value, or ordinal anchor. No synonym or alias merging.
pub(crate) fn numbered_property_identity(text: &str) -> Option<(String, String)> {
    let words: Vec<_> = text.split_whitespace().collect();
    if !matches!(words.first().copied()?, "The" | "O" | "A") {
        return None;
    }
    let end = words
        .iter()
        .position(|word| matches!(*word, "is" | "are" | "é" | "está" | "estão"))?;
    let scope = words.get(1..end)?;
    let relation = numbered_property_relation(scope)?;
    let entity = &scope[relation + 1..];
    let entity = if entity
        .first()
        .is_some_and(|word| word.eq_ignore_ascii_case("the"))
    {
        &entity[1..]
    } else {
        entity
    };
    Some((
        entity.join(" ").to_lowercase(),
        scope[..relation].join(" ").to_lowercase(),
    ))
}

/// Recognize only a complete, short copular state assertion. No noun-to-verb
/// inference, affix heuristics, embedded conditions or cross-entity matching.
fn binary_clause(tokens: &[String]) -> Option<BinaryClause<'_>> {
    let (first, rest) = tokens.split_first()?;
    if !matches!(first.as_str(), "the" | "o" | "a" | "os" | "as") {
        return None;
    }
    let verb = rest.iter().position(|t| {
        matches!(
            t.as_str(),
            "is" | "are" | "remains" | "remain" | "esta" | "estao" | "permanece" | "permanecem"
        )
    })?;
    let portuguese = matches!(first.as_str(), "o" | "a" | "os" | "as");
    let preverbal_negation = portuguese
        && verb > 0
        && rest[verb - 1] == "nao"
        && matches!(
            rest[verb].as_str(),
            "esta" | "estao" | "permanece" | "permanecem"
        );
    let subject_end = verb - usize::from(preverbal_negation);
    let subject = &rest[..subject_end];
    if (subject.is_empty()
        || subject.len() > 5
        || subject
            .iter()
            .any(|t| PROP_STOPWORDS.contains(&t.as_str()) || is_negation(t)))
        && !numbered_property_scope(&subject.iter().map(String::as_str).collect::<Vec<_>>())
    {
        return None;
    }
    let (negated, predicate) = match &rest[verb + 1..] {
        [p] => (preverbal_negation, p.as_str()),
        [n, p] if !preverbal_negation && matches!(n.as_str(), "not" | "nao") => (true, p.as_str()),
        _ => return None,
    };
    if matches!(
        predicate,
        "ligado"
            | "desligado"
            | "ligada"
            | "desligada"
            | "ligados"
            | "desligados"
            | "ligadas"
            | "desligadas"
    ) && !operational_power_scope(first, subject, &rest[verb], predicate)
    {
        return None;
    }
    let (axis, &(positive, _)) = BINARY_STATES
        .iter()
        .enumerate()
        .find(|(_, (a, b))| predicate == *a || predicate == *b)?;
    Some(BinaryClause {
        subject,
        axis,
        positive: predicate == positive,
        predicate,
        negated,
    })
}

/// Separate two complete binary state assertions joined by an affirmative
/// conjunction. Never infer a missing subject or split a conditional, quoted,
/// disjunctive or otherwise qualified assertion using this narrow grammar.
pub(crate) fn coordinated_binary_states(sentence: &str) -> Option<(&str, &str)> {
    if sentence.contains([
        '"', '\u{201c}', '\u{201d}', '\u{00ab}', '\u{00bb}', '?', ':', ';',
    ]) {
        return None;
    }
    for (offset, len) in word_spans(sentence) {
        let connector = &sentence[offset..offset + len];
        if !matches!(connector.to_ascii_lowercase().as_str(), "and" | "e") {
            continue;
        }
        let left = sentence[..offset].trim().trim_end_matches(',').trim();
        let right = sentence[offset + len..].trim();
        let left_tokens = tokens_of(left);
        let right_tokens = tokens_of(right);
        if binary_clause(&left_tokens).is_some() && binary_clause(&right_tokens).is_some() {
            return Some((left, right));
        }
    }
    None
}

/// A complete binary assertion followed by a separately introduced question
/// retains its factual force. Only an explicit comma + conjunction, a strict
/// left-hand state and a short reporting subject qualify. Never split inside
/// the question's complement, a quotation or a conditional.
pub(crate) fn binary_assertion_then_question(sentence: &str) -> Option<(&str, &str)> {
    let sentence = sentence.trim().strip_suffix('.').unwrap_or(sentence.trim());
    let (left, rest) = sentence.split_once(',')?;
    if sentence.len() > 4096
        || sentence.contains([
            '"', '\u{201c}', '\u{201d}', '\u{00ab}', '\u{00bb}', '?', ':', ';', '(', ')', '.', '!',
            '\r', '\n',
        ])
        || rest.contains(',')
    {
        return None;
    }
    let left = left.trim();
    let right = rest.trim();
    let (connector, rhs) = right.split_once(char::is_whitespace)?;
    let connector = connector.to_ascii_lowercase();
    let left_tokens = strict_binary_tokens(left)?;
    binary_clause(&left_tokens)?;
    let portuguese = left_tokens[0] != "the";
    if !(if portuguese {
        matches!(connector.as_str(), "e" | "mas")
    } else {
        matches!(connector.as_str(), "and" | "but")
    }) {
        return None;
    }
    let rhs = rhs.trim();
    if !rhs
        .chars()
        .all(|c| c.is_alphanumeric() || c == ' ' || c == '\t')
    {
        return None;
    }
    let rhs_tokens = tokens_of(rhs);
    let verb = rhs_tokens
        .iter()
        .position(|word| is_question_reporting_verb(word))?;
    if !(2..=4).contains(&verb)
        || !(if portuguese {
            matches!(rhs_tokens[0].as_str(), "o" | "a" | "os" | "as")
        } else {
            rhs_tokens[0] == "the"
        })
        || rhs_tokens[1..verb]
            .iter()
            .any(|word| PROP_STOPWORDS.contains(&word.as_str()) || is_negation(word))
        // A subsequent coordinated assertion or correction may carry an
        // independent fact. The prefix-only proof must never discard it.
        || rhs_tokens[verb + 1..].iter().any(|word| {
            matches!(word.as_str(), "and" | "or" | "but" | "yet" | "however" | "although" | "whereas" | "while" | "e" | "ou" | "mas" | "porem" | "contudo" | "entretanto" | "embora" | "enquanto")
        })
        || !has_reported_question(&canonical(rhs))
    {
        return None;
    }
    Some((left, rhs))
}

/// Recover an explicit subject and, when unambiguous, its copula for a
/// second coordinated binary predicate. The returned prefix is copied from
/// the source; the right-hand evidence excerpt is never rewritten.
pub(crate) fn coordinated_shared_binary_states(sentence: &str) -> Option<(&str, &str, String)> {
    if sentence.contains([
        '"', '\u{201c}', '\u{201d}', '\u{00ab}', '\u{00bb}', '?', ':', ';', '(', ')',
    ]) {
        return None;
    }
    for (offset, len) in word_spans(sentence) {
        let connector = &sentence[offset..offset + len];
        if !matches!(connector.to_ascii_lowercase().as_str(), "and" | "e") {
            continue;
        }
        let left = sentence[..offset].trim().trim_end_matches(',').trim();
        let right = sentence[offset + len..].trim();
        let lhs = tokens_of(left);
        let rhs = tokens_of(right);
        let Some(frame) = binary_clause(&lhs) else {
            continue;
        };
        let portuguese = lhs[0] != "the";
        if portuguese != connector.eq_ignore_ascii_case("e") || rhs.is_empty() || rhs.len() > 3 {
            continue;
        }
        let subject_end = 1 + frame.subject.len();
        let verb_index = subject_end + usize::from(portuguese && lhs[subject_end] == "nao");
        let verb = &lhs[verb_index];
        let repeated_verb =
            rhs[0] == *verb || (portuguese && rhs[0] == "nao" && rhs.get(1) == Some(verb));
        // Negation before a shared auxiliary may govern both predicates.
        // Only recover that case when the second auxiliary is explicit.
        if !repeated_verb && (frame.negated || rhs.len() > 2) {
            continue;
        }
        let spans = word_spans(left);
        if spans.len() != lhs.len() {
            continue;
        }
        let last = if repeated_verb {
            subject_end - 1
        } else {
            verb_index
        };
        let (start, size) = spans[last];
        let prefix = &left[..start + size];
        let expanded = tokens_of(&format!("{prefix} {right}"));
        if binary_clause(&expanded).is_some_and(|other| other.subject == frame.subject) {
            return Some((left, right, prefix.to_string()));
        }
    }
    None
}

/// Negation of a shared copula followed by two properties can deny either
/// the conjunction or its first member. Neither individual property is
/// entailed under every reading. Keep the original assertion contextual.
pub(crate) fn has_ambiguous_binary_negation(sentence: &str) -> bool {
    for (offset, len) in word_spans(sentence) {
        let connector = &sentence[offset..offset + len];
        if !matches!(connector.to_ascii_lowercase().as_str(), "and" | "e") {
            continue;
        }
        let lhs = tokens_of(sentence[..offset].trim());
        let rhs = tokens_of(sentence[offset + len..].trim());
        let Some(frame) = binary_clause(&lhs) else {
            continue;
        };
        if !frame.negated || (lhs[0] != "the") != connector.eq_ignore_ascii_case("e") {
            continue;
        }
        if let [predicate] = rhs.as_slice() {
            return BINARY_STATES
                .iter()
                .any(|(a, b)| predicate == a || predicate == b);
        }
    }
    false
}

/// A bounded disjunction does not establish either alternative in isolation.
/// Recognize full binary frames and alternatives sharing a subject/copula;
/// do not treat arbitrary occurrences of "or" as epistemic uncertainty.
pub(crate) fn has_binary_disjunction(sentence: &str) -> bool {
    binary_disjunction_frames(sentence).is_some()
}

/// Parse repeated, homogeneous disjunctions. A list either repeats the
/// complete frame in each alternative or shares the first subject/copula.
/// Do not guess the subject of a bare predicate after an explicit new one.
fn binary_disjunction_frames(sentence: &str) -> Option<Vec<Vec<String>>> {
    if let Some((left, right)) = binary_disjunction_parts(sentence) {
        return Some(vec![left, right]);
    }
    let tokens = tokens_of(sentence);
    let tokens = if matches!(tokens.first().map(String::as_str), Some("either" | "ou")) {
        &tokens[1..]
    } else {
        &tokens[..]
    };
    let connector = match tokens.first()?.as_str() {
        "the" => "or",
        "o" | "a" | "os" | "as" => "ou",
        _ => return None,
    };
    let parts: Vec<_> = tokens.split(|token| token == connector).collect();
    if parts.len() < 3 {
        return None;
    }
    let first = binary_clause(parts[0])?;
    let subject_end = 1 + first.subject.len();
    let verb_index = subject_end + usize::from(parts[0][subject_end] == "nao");
    let mut frames = vec![parts[0].to_vec()];
    let explicit = binary_clause(parts[1]).is_some();
    for part in &parts[1..] {
        let frame = if explicit {
            binary_clause(part)?;
            part.to_vec()
        } else {
            // Only bare known predicates; not a mixture of explicit and
            // inherited subjects, and not a guessed auxiliary or negation.
            if part.len() != 1 {
                return None;
            }
            let mut expanded = parts[0][..subject_end].to_vec();
            expanded.push(parts[0][verb_index].clone());
            expanded.extend_from_slice(part);
            binary_clause(&expanded)?;
            expanded
        };
        frames.push(frame);
    }
    Some(frames)
}

fn binary_disjunction_parts(sentence: &str) -> Option<(Vec<String>, Vec<String>)> {
    for (offset, len) in word_spans(sentence) {
        let connector = &sentence[offset..offset + len];
        if !matches!(connector.to_ascii_lowercase().as_str(), "or" | "ou") {
            continue;
        }
        let lhs = tokens_of(sentence[..offset].trim());
        let rhs = tokens_of(sentence[offset + len..].trim());
        let lhs = if matches!(lhs.first().map(String::as_str), Some("either" | "ou")) {
            &lhs[1..]
        } else {
            &lhs[..]
        };
        let Some(frame) = binary_clause(lhs) else {
            continue;
        };
        if (lhs[0] != "the") != connector.eq_ignore_ascii_case("ou") {
            continue;
        }
        if binary_clause(&rhs).is_some() {
            return Some((lhs.to_vec(), rhs));
        }
        let subject_end = 1 + frame.subject.len();
        let verb_index = subject_end + usize::from(lhs[subject_end] == "nao");
        let mut expanded = lhs[..subject_end].to_vec();
        if rhs.first() != Some(&lhs[verb_index])
            && !(rhs.first().is_some_and(|t| t == "nao") && rhs.get(1) == Some(&lhs[verb_index]))
        {
            expanded.push(lhs[verb_index].clone());
        }
        expanded.extend(rhs);
        if binary_clause(&expanded).is_some() {
            return Some((lhs.to_vec(), expanded));
        }
    }
    None
}

type BinaryScope = (Vec<String>, usize);

#[derive(Clone)]
struct BinaryLiteral {
    scope: BinaryScope,
    value: bool,
}

impl From<&BinaryClause<'_>> for BinaryLiteral {
    fn from(frame: &BinaryClause<'_>) -> Self {
        Self {
            scope: (frame.subject.to_vec(), frame.axis),
            value: frame.positive ^ frame.negated,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BinaryConstraintResult {
    Inconsistent,
    Undetermined,
    BudgetExhausted,
    Entailed(bool),
}

/// Check residual 2-CNF satisfiability and prove a signed query when its
/// opposite implies it. Called only after unit propagation reaches a fixed
/// point, so every clause mentioning a known scope is already satisfied.
fn unresolved_binary_constraint_result(
    disjunctions: &[(BinaryLiteral, BinaryLiteral)],
    known: &BTreeMap<BinaryScope, bool>,
    claim: &BinaryLiteral,
) -> BinaryConstraintResult {
    let mut indices = BTreeMap::new();
    let mut edges = Vec::new();
    for (left, right) in disjunctions {
        if known.contains_key(&left.scope) || known.contains_key(&right.scope) {
            continue;
        }
        let mut node = |literal: &BinaryLiteral| {
            let next = indices.len();
            let index = *indices.entry(literal.scope.clone()).or_insert(next);
            index * 2 + usize::from(literal.value)
        };
        let a = node(left);
        let b = node(right);
        edges.push((a ^ 1, b));
        edges.push((b ^ 1, a));
    }
    let mut graph = vec![Vec::new(); indices.len() * 2];
    for (from, to) in edges {
        graph[from].push(to);
    }
    let reaches = |start: usize, target: usize| {
        let mut seen = vec![false; graph.len()];
        let mut stack = vec![start];
        while let Some(node) = stack.pop() {
            if node == target {
                return true;
            }
            if !seen[node] {
                seen[node] = true;
                stack.extend(graph[node].iter().copied());
            }
        }
        false
    };
    let consistent = (0..graph.len())
        .step_by(2)
        .all(|node| !(reaches(node, node ^ 1) && reaches(node ^ 1, node)));
    if !consistent {
        return BinaryConstraintResult::Inconsistent;
    }
    if let Some(value) = known.get(&claim.scope) {
        return BinaryConstraintResult::Entailed(*value == claim.value);
    }
    let Some(index) = indices.get(&claim.scope) else {
        return BinaryConstraintResult::Undetermined;
    };
    let node = index * 2 + usize::from(claim.value);
    if reaches(node ^ 1, node) {
        BinaryConstraintResult::Entailed(true)
    } else if reaches(node, node ^ 1) {
        BinaryConstraintResult::Entailed(false)
    } else {
        BinaryConstraintResult::Undetermined
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SatSearch {
    Satisfiable,
    Unsatisfiable,
    BudgetExhausted,
}

/// Remove repeated literals and tautological clauses before branching. A
/// tautology is always satisfied; repeated copies of a literal are a single
/// constraint, not independent alternatives. Keep empty clauses intact.
fn normalize_indexed_cnf(clauses: &mut Vec<Vec<(usize, bool)>>) {
    clauses.retain_mut(|clause| {
        if clause.len() < 2 {
            return true;
        }
        clause.sort_unstable();
        clause.dedup();
        !clause.windows(2).any(|pair| pair[0].0 == pair[1].0)
    });
}

/// Deterministic DPLL with a shared search-node budget. Exhaustion is not
/// evidence of unsatisfiability. Every recursive branch fixes a new variable.
fn search_residual_cnf(
    clauses: &[Vec<(usize, bool)>],
    mut assignment: Vec<Option<bool>>,
    budget: &mut usize,
) -> SatSearch {
    if *budget == 0 {
        return SatSearch::BudgetExhausted;
    }
    *budget -= 1;
    let branch = loop {
        let mut changed = false;
        let mut shortest: Option<(usize, usize, bool)> = None;
        for clause in clauses {
            if clause
                .iter()
                .any(|&(i, value)| assignment[i] == Some(value))
            {
                continue;
            }
            let mut pending = clause.iter().filter(|&&(i, _)| assignment[i].is_none());
            let Some(&(index, value)) = pending.next() else {
                return SatSearch::Unsatisfiable;
            };
            let count = 1 + pending.count();
            if count == 1 {
                assignment[index] = Some(value);
                changed = true;
            } else if shortest.is_none_or(|(best, _, _)| count < best) {
                shortest = Some((count, index, value));
            }
        }
        if changed {
            continue;
        }
        break shortest;
    };
    let Some((_, index, value)) = branch else {
        return SatSearch::Satisfiable;
    };
    let mut first = assignment.clone();
    first[index] = Some(value);
    match search_residual_cnf(clauses, first, budget) {
        SatSearch::Unsatisfiable => {
            assignment[index] = Some(!value);
            search_residual_cnf(clauses, assignment, budget)
        }
        other => other,
    }
}

/// Prove a signed atom only when one assignment has a model and the opposite
/// assignment is proven impossible. Both searches share the same budget.
fn residual_cnf_constraint_result(
    residual: &[Vec<BinaryLiteral>],
    known: &BTreeMap<BinaryScope, bool>,
    claim: &BinaryLiteral,
    mut budget: usize,
) -> BinaryConstraintResult {
    let mut indices = BTreeMap::new();
    let mut clauses: Vec<Vec<_>> = residual
        .iter()
        .map(|clause| {
            clause
                .iter()
                .map(|literal| {
                    let next = indices.len();
                    let index = *indices.entry(literal.scope.clone()).or_insert(next);
                    (index, literal.value)
                })
                .collect()
        })
        .collect();
    normalize_indexed_cnf(&mut clauses);
    let assignment = vec![None; indices.len()];
    if let Some(value) = known.get(&claim.scope) {
        return match search_residual_cnf(&clauses, assignment, &mut budget) {
            SatSearch::Satisfiable => BinaryConstraintResult::Entailed(*value == claim.value),
            SatSearch::Unsatisfiable => BinaryConstraintResult::Inconsistent,
            SatSearch::BudgetExhausted => BinaryConstraintResult::BudgetExhausted,
        };
    }
    let Some(&index) = indices.get(&claim.scope) else {
        return match search_residual_cnf(&clauses, assignment, &mut budget) {
            SatSearch::Unsatisfiable => BinaryConstraintResult::Inconsistent,
            SatSearch::Satisfiable => BinaryConstraintResult::Undetermined,
            SatSearch::BudgetExhausted => BinaryConstraintResult::BudgetExhausted,
        };
    };
    let mut positive = assignment.clone();
    positive[index] = Some(claim.value);
    let mut negative = assignment;
    negative[index] = Some(!claim.value);
    let positive = search_residual_cnf(&clauses, positive, &mut budget);
    let negative = search_residual_cnf(&clauses, negative, &mut budget);
    match (positive, negative) {
        (SatSearch::BudgetExhausted, _) | (_, SatSearch::BudgetExhausted) => {
            BinaryConstraintResult::BudgetExhausted
        }
        (SatSearch::Satisfiable, SatSearch::Unsatisfiable) => {
            BinaryConstraintResult::Entailed(true)
        }
        (SatSearch::Unsatisfiable, SatSearch::Satisfiable) => {
            BinaryConstraintResult::Entailed(false)
        }
        (SatSearch::Unsatisfiable, SatSearch::Unsatisfiable) => {
            BinaryConstraintResult::Inconsistent
        }
        _ => BinaryConstraintResult::Undetermined,
    }
}

/// A flat homogeneous conjunction or disjunction of known signed states.
/// Mixed operators, group negation and guessed ellipsis are not parsed.
fn compound_binary_formula(text: &str) -> Option<(bool, Vec<BinaryLiteral>)> {
    let (conjunction, frames) = if let Some((left, right)) = coordinated_binary_states(text) {
        (true, vec![tokens_of(left), tokens_of(right)])
    } else if let Some((left, right, prefix)) = coordinated_shared_binary_states(text) {
        (
            true,
            vec![tokens_of(left), tokens_of(&format!("{prefix} {right}"))],
        )
    } else {
        let frames = binary_disjunction_frames(text)?;
        // A leading negated shared copula can change the scope of OR.
        if frames
            .iter()
            .any(|tokens| binary_clause(tokens).is_none_or(|frame| frame.negated))
        {
            return None;
        }
        (false, frames)
    };
    if !(2..=8).contains(&frames.len()) {
        return None;
    }
    let literals = frames
        .iter()
        .map(|tokens| binary_clause(tokens).map(|frame| BinaryLiteral::from(&frame)))
        .collect::<Option<Vec<_>>>()?;
    Some((conjunction, literals))
}

/// Compile explicit flat formulae into CNF, applying De Morgan's law when
/// testing the complement. A compound claim is not a union of lexical votes.
fn append_binary_formula(
    clauses: &mut Vec<Vec<BinaryLiteral>>,
    conjunction: bool,
    literals: &[BinaryLiteral],
    negate: bool,
) {
    let signed: Vec<_> = literals
        .iter()
        .cloned()
        .map(|mut literal| {
            literal.value ^= negate;
            literal
        })
        .collect();
    if conjunction ^ negate {
        clauses.extend(signed.into_iter().map(|literal| vec![literal]));
    } else {
        clauses.push(signed);
    }
}

#[derive(Clone)]
enum GroupedBinaryFormula {
    Atom(BinaryLiteral),
    Flat(bool, Vec<BinaryLiteral>),
    Group(bool, Vec<GroupedBinaryFormula>),
    Not(Box<GroupedBinaryFormula>),
}

fn outer_binary_group(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('(')?.strip_suffix(')')?;
    let mut depth = 0usize;
    for ch in inner.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    (depth == 0).then_some(inner)
}

fn first_binary_group_end(text: &str) -> Option<usize> {
    if !text.starts_with('(') {
        return None;
    }
    let mut nesting = 0usize;
    for (offset, ch) in text.char_indices() {
        match ch {
            '(' => nesting += 1,
            ')' => {
                nesting = nesting.checked_sub(1)?;
                if nesting == 0 {
                    return Some(offset);
                }
            }
            _ => {}
        }
    }
    None
}

fn material_implication(
    left: GroupedBinaryFormula,
    right: GroupedBinaryFormula,
) -> GroupedBinaryFormula {
    GroupedBinaryFormula::Group(
        false,
        vec![GroupedBinaryFormula::Not(Box::new(left)), right],
    )
}

// Count the existing postfix representation without allocating or cloning it.
// This prevents nested equivalences from expanding their operand trees without
// a bound; the certificate format and the solver's independent limits remain
// unchanged.
fn expanded_binary_tokens(formula: &GroupedBinaryFormula) -> usize {
    match formula {
        GroupedBinaryFormula::Atom(_) => 1,
        GroupedBinaryFormula::Flat(_, literals) => {
            literals.len().saturating_mul(2).saturating_sub(1)
        }
        GroupedBinaryFormula::Group(_, children) => children
            .iter()
            .fold(children.len().saturating_sub(1), |count, child| {
                count.saturating_add(expanded_binary_tokens(child))
            }),
        GroupedBinaryFormula::Not(inner) => expanded_binary_tokens(inner).saturating_add(1),
    }
}

fn bounded_binary_equivalence(
    left: GroupedBinaryFormula,
    right: GroupedBinaryFormula,
) -> Option<GroupedBinaryFormula> {
    const MAX_EQUIVALENCE_TOKENS: usize = 512;
    let expanded = expanded_binary_tokens(&left)
        .saturating_add(expanded_binary_tokens(&right))
        .saturating_mul(2)
        .saturating_add(5);
    if expanded > MAX_EQUIVALENCE_TOKENS {
        return None;
    }
    Some(GroupedBinaryFormula::Group(
        true,
        vec![
            material_implication(left.clone(), right.clone()),
            material_implication(right, left),
        ],
    ))
}

/// Parse exactly `if (A) then (B)` or `se (A) então (B)`.
/// Explicit operand boundaries are mandatory: no inferred scope, causal
/// interpretation, or assertion of either operand in isolation.
fn grouped_binary_implication(text: &str, depth: usize) -> Option<GroupedBinaryFormula> {
    let open = text.find('(')?;
    let prefix = canonical(text[..open].trim());
    let connector = match prefix.as_str() {
        "if" => "then",
        "se" => "entao",
        _ => return None,
    };
    let close = open + first_binary_group_end(&text[open..])?;
    let tail = text[close + 1..].trim();
    let next_open = tail.find('(')?;
    if canonical(tail[..next_open].trim()) != connector {
        return None;
    }
    let left = grouped_binary_formula(&text[open + 1..close], depth + 1)?;
    let right = grouped_binary_formula(outer_binary_group(&tail[next_open..])?, depth + 1)?;
    // Material implication: A -> B is exactly (!A || B).
    Some(material_implication(left, right))
}

/// Only explicit grouping determines mixed operator precedence. At each
/// level, accept a homogeneous connector; never infer a missing group.
fn grouped_binary_formula(text: &str, depth: usize) -> Option<GroupedBinaryFormula> {
    let text = text.trim();
    if depth > 12
        || text.is_empty()
        || text.len() > 4096
        || !text
            .chars()
            .all(|c| c.is_alphanumeric() || c.is_whitespace() || matches!(c, '(' | ')'))
    {
        return None;
    }
    if !text.contains(['(', ')']) {
        if let Some((and, literals)) = compound_binary_formula(text) {
            return Some(GroupedBinaryFormula::Flat(and, literals));
        }
        let tokens = tokens_of(text);
        if tokens
            .iter()
            .any(|t| matches!(t.as_str(), "and" | "or" | "e" | "ou"))
        {
            return None;
        }
        return Some(GroupedBinaryFormula::Atom(BinaryLiteral::from(
            &binary_clause(&tokens)?,
        )));
    }
    if let Some(inner) = outer_binary_group(text) {
        return grouped_binary_formula(inner, depth + 1);
    }
    // Infix conditionals have an explicit direction. Compound equivalence
    // is expanded only after checking its bounded postfix size.
    if let Some(close) = first_binary_group_end(text) {
        let tail = text[close + 1..].trim();
        if let Some(open) = tail.find('(') {
            let connector = tokens_of(&tail[..open]);
            let words: Vec<_> = connector.iter().map(String::as_str).collect();
            let direction = match words.as_slice() {
                ["only", "if"] | ["somente", "se"] => Some(1),
                ["if"] | ["se"] => Some(-1),
                ["if", "and", "only", "if"] | ["se", "e", "somente", "se"] => Some(0),
                _ => None,
            };
            if let Some(direction) = direction {
                if !tail[..open]
                    .chars()
                    .all(|ch| ch.is_alphabetic() || ch.is_whitespace())
                {
                    return None;
                }
                let left = grouped_binary_formula(&text[1..close], depth + 1)?;
                let right = grouped_binary_formula(outer_binary_group(&tail[open..])?, depth + 1)?;
                return match direction {
                    1 => Some(material_implication(left, right)),
                    -1 => Some(material_implication(right, left)),
                    _ => bounded_binary_equivalence(left, right),
                };
            }
        }
    }
    if text
        .find('(')
        .is_some_and(|open| matches!(canonical(text[..open].trim()).as_str(), "if" | "se"))
    {
        return grouped_binary_implication(text, depth);
    }
    // The natural-language negation must govern exactly one explicit group.
    // Do not guess its scope when a connector follows the closing parenthesis.
    if let Some(open) = text.find('(') {
        let prefix = tokens_of(&text[..open]);
        if matches!(
            prefix
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .as_slice(),
            ["it", "is", "not", "true", "that"] | ["nao", "e", "verdade", "que"]
        ) {
            let inner = outer_binary_group(&text[open..])?;
            return Some(GroupedBinaryFormula::Not(Box::new(grouped_binary_formula(
                inner,
                depth + 1,
            )?)));
        }
    }
    let mut nesting = 0usize;
    let mut previous = 0;
    let mut splits = Vec::new();
    let mut connector = None;
    for (offset, len) in word_spans(text) {
        for ch in text[previous..offset].chars() {
            match ch {
                '(' => nesting += 1,
                ')' => nesting = nesting.checked_sub(1)?,
                _ => {}
            }
        }
        previous = offset + len;
        let word = text[offset..previous].to_ascii_lowercase();
        if nesting == 0 && matches!(word.as_str(), "and" | "or" | "e" | "ou") {
            if connector.as_ref().is_some_and(|first| first != &word) {
                return None;
            }
            connector = Some(word);
            splits.push((offset, previous));
        }
    }
    for ch in text[previous..].chars() {
        match ch {
            '(' => nesting += 1,
            ')' => nesting = nesting.checked_sub(1)?,
            _ => {}
        }
    }
    if nesting != 0 || splits.len() > 7 {
        return None;
    }
    if let Some(connector) = connector {
        let mut children = Vec::new();
        let mut start = 0;
        for (left, right) in splits {
            children.push(grouped_binary_formula(&text[start..left], depth + 1)?);
            start = right;
        }
        children.push(grouped_binary_formula(&text[start..], depth + 1)?);
        return Some(GroupedBinaryFormula::Group(
            matches!(connector.as_str(), "and" | "e"),
            children,
        ));
    }
    let (start, len) = *word_spans(text).first()?;
    if start == 0 && matches!(canonical(&text[..len]).as_str(), "not" | "nao") {
        let inner = outer_binary_group(text[len..].trim())?;
        return Some(GroupedBinaryFormula::Not(Box::new(grouped_binary_formula(
            inner,
            depth + 1,
        )?)));
    }
    None
}

/// Distribute OR over AND only within explicit size limits. Exhaustion of
/// compilation capacity is not a proof. Group negation follows De Morgan.
fn grouped_binary_cnf(
    formula: &GroupedBinaryFormula,
    negate: bool,
) -> Option<Vec<Vec<BinaryLiteral>>> {
    const MAX_CLAUSES: usize = 256;
    const MAX_WIDTH: usize = 64;
    match formula {
        GroupedBinaryFormula::Atom(literal) => {
            let mut literal = literal.clone();
            literal.value ^= negate;
            Some(vec![vec![literal]])
        }
        GroupedBinaryFormula::Flat(and, literals) => {
            let mut clauses = Vec::new();
            append_binary_formula(&mut clauses, *and, literals, negate);
            Some(clauses)
        }
        GroupedBinaryFormula::Not(inner) => grouped_binary_cnf(inner, !negate),
        GroupedBinaryFormula::Group(and, children) => {
            let conjunction = *and ^ negate;
            let mut clauses = if conjunction {
                Vec::new()
            } else {
                vec![vec![]]
            };
            for child in children {
                let next = grouped_binary_cnf(child, negate)?;
                if conjunction {
                    if clauses.len() + next.len() > MAX_CLAUSES {
                        return None;
                    }
                    clauses.extend(next);
                } else {
                    if clauses.len() * next.len() > MAX_CLAUSES {
                        return None;
                    }
                    let mut distributed = Vec::new();
                    for left in &clauses {
                        for right in &next {
                            if left.len() + right.len() > MAX_WIDTH {
                                return None;
                            }
                            let mut clause = left.clone();
                            clause.extend(right.iter().cloned());
                            distributed.push(clause);
                        }
                    }
                    clauses = distributed;
                }
            }
            Some(clauses)
        }
    }
}

fn search_binary_formula(clauses: &[Vec<BinaryLiteral>], budget: &mut usize) -> SatSearch {
    let mut indices = BTreeMap::new();
    let mut indexed: Vec<Vec<_>> = clauses
        .iter()
        .map(|clause| {
            clause
                .iter()
                .map(|literal| {
                    let next = indices.len();
                    let index = *indices.entry(literal.scope.clone()).or_insert(next);
                    (index, literal.value)
                })
                .collect()
        })
        .collect();
    if indices.len() > 256 {
        return SatSearch::BudgetExhausted;
    }
    normalize_indexed_cnf(&mut indexed);
    search_residual_cnf(&indexed, vec![None; indices.len()], budget)
}

/// Evaluate an entire supported compound query in one fully parsed record.
/// A recognized but undecidable formula is handled explicitly, not passed to
/// lexical fallback. Unrecognized records retain the historical evaluator.
pub(crate) fn compound_binary_claim_result(
    state: &str,
    claim: &str,
) -> Option<BinaryConstraintResult> {
    compound_binary_records_result(&[state], claim)
}

/// A parenthesized Boolean expression must not be fed into a clause
/// splitter that ignores grouping. Detect even malformed or unsupported
/// grouped binary syntax, but leave ordinary parenthetical prose alone.
pub(crate) fn grouped_binary_fallback_blocked(records: &[&str], claim: &str) -> bool {
    let grouped = |text: &str| {
        text.trim()
            .trim_end_matches('.')
            .split(['.', ';'])
            .any(|part| {
                if !part.contains(['(', ')']) {
                    return false;
                }
                let tokens = tokens_of(part);
                tokens.iter().any(|t| {
                    matches!(
                        t.as_str(),
                        "and" | "or" | "e" | "ou" | "not" | "nao" | "if" | "then" | "se" | "entao"
                    )
                }) && tokens
                    .iter()
                    .any(|t| BINARY_STATES.iter().any(|(yes, no)| t == yes || t == no))
            })
    };
    grouped(claim) || records.iter().any(|record| grouped(record))
}

// Independent records do not establish co-reference merely by repeating a
// generic noun. Require the same explicit numeric identifier as part of
// each complete subject frame before combining premises across records.
fn identified_binary_formula(formula: &GroupedBinaryFormula) -> bool {
    let identified = |literal: &BinaryLiteral| {
        let subject = &literal.scope.0;
        subject.len() >= 2
            && subject
                .last()
                .is_some_and(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
    };
    match formula {
        GroupedBinaryFormula::Atom(literal) => identified(literal),
        GroupedBinaryFormula::Flat(_, literals) => literals.iter().all(identified),
        GroupedBinaryFormula::Group(_, children) => children.iter().all(identified_binary_formula),
        GroupedBinaryFormula::Not(inner) => identified_binary_formula(inner),
    }
}

fn parse_binary_record_part(part: &str, independent: bool) -> Option<GroupedBinaryFormula> {
    let facts = clause_facts(part);
    if facts.source.is_some()
        || facts.correction
        || facts.temporal != "unspecified"
        || has_epistemic_uncertainty(part)
        || has_normative_condition(part)
    {
        return None;
    }
    let formula = grouped_binary_formula(part, 0)?;
    if independent && !identified_binary_formula(&formula) {
        return None;
    }
    if matches!(formula, GroupedBinaryFormula::Atom(_))
        && !part.contains(['(', ')'])
        && facts.modality != "asserted"
    {
        return None;
    }
    Some(formula)
}

fn parse_binary_records(
    records: &[&str],
    claim: &str,
) -> Option<(GroupedBinaryFormula, Vec<GroupedBinaryFormula>)> {
    let independent = records.len() > 1;
    if !(1..=32).contains(&records.len())
        || records.iter().any(|state| {
            !state.chars().all(|c| {
                c.is_alphanumeric() || c.is_whitespace() || matches!(c, '.' | ';' | '(' | ')')
            })
        })
        || !claim
            .trim()
            .trim_end_matches('.')
            .chars()
            .all(|c| c.is_alphanumeric() || c.is_whitespace() || matches!(c, '(' | ')'))
        || has_epistemic_uncertainty(claim)
        || has_normative_condition(claim)
        || explicit_state_query_window(claim).is_some()
    {
        return None;
    }
    let query = grouped_binary_formula(claim.trim().trim_end_matches('.'), 0)?;
    if !independent
        && matches!(query, GroupedBinaryFormula::Atom(_))
        && !records[0].contains(['(', ')'])
        && !claim.contains(['(', ')'])
    {
        return None;
    }
    if independent && !identified_binary_formula(&query) {
        return None;
    }
    let parts: Vec<_> = records
        .iter()
        .flat_map(|state| {
            state
                .trim()
                .trim_end_matches('.')
                .split(['.', ';'])
                .map(str::trim)
        })
        .collect();
    if !(1..=32).contains(&parts.len()) {
        return None;
    }
    let mut formulas = Vec::new();
    let mut has_compound = !matches!(query, GroupedBinaryFormula::Atom(_));
    for part in parts {
        let formula = parse_binary_record_part(part, independent)?;
        has_compound |= !matches!(formula, GroupedBinaryFormula::Atom(_));
        formulas.push(formula);
    }
    // Preserve the existing direct-observation conflict path for atomic
    // queries over only atomic premises.
    if independent && !has_compound {
        return None;
    }
    Some((query, formulas))
}

/// A verified inconsistent subset is grounds for abstention, never a proof
/// of query polarity or completeness. Select only whole, strictly parsed
/// records; do not salvage individual clauses from an unsupported record.
/// The caller invokes this only when the complete symbolic parse failed.
pub(crate) fn partial_binary_inconsistency(records: &[&str], claim: &str) -> bool {
    if !(3..=10).contains(&records.len()) {
        return false;
    }
    let selected: Vec<_> = records
        .iter()
        .copied()
        .filter(|record| {
            if record.len() > 4096
                || !record.chars().all(|c| {
                    c.is_alphanumeric() || c.is_whitespace() || matches!(c, '.' | ';' | '(' | ')')
                })
            {
                return false;
            }
            let mut parts = record.trim().trim_end_matches('.').split(['.', ';']);
            parts
                .by_ref()
                .take(32)
                .all(|part| parse_binary_record_part(part.trim(), true).is_some())
                && parts.next().is_none()
        })
        .collect();
    if selected.len() < 2 || selected.len() == records.len() {
        return false;
    }
    if compound_binary_records_result(&selected, claim)
        != Some(BinaryConstraintResult::Inconsistent)
    {
        return false;
    }
    // The separate tree enumerator must agree. Keep the original full-set
    // certificate contract: no partial-set certificate or polarity is emitted.
    let indices: Vec<_> = (0..selected.len()).collect();
    verify_binary_conflict_subset(&selected, claim, &indices)
}

pub(crate) fn compound_binary_records_result(
    records: &[&str],
    claim: &str,
) -> Option<BinaryConstraintResult> {
    compound_binary_records_with_budget(records, claim, 8192)
}

fn compound_binary_records_with_budget(
    records: &[&str],
    claim: &str,
    mut budget: usize,
) -> Option<BinaryConstraintResult> {
    let (query, formulas) = parse_binary_records(records, claim)?;
    let mut clauses = Vec::new();
    for formula in &formulas {
        let Some(compiled) = grouped_binary_cnf(formula, false) else {
            return Some(BinaryConstraintResult::BudgetExhausted);
        };
        if clauses.len() + compiled.len() > 1024 {
            return Some(BinaryConstraintResult::BudgetExhausted);
        }
        clauses.extend(compiled);
    }
    let mut positive = clauses.clone();
    let (Some(yes_cnf), Some(no_cnf)) = (
        grouped_binary_cnf(&query, false),
        grouped_binary_cnf(&query, true),
    ) else {
        return Some(BinaryConstraintResult::BudgetExhausted);
    };
    positive.extend(yes_cnf);
    clauses.extend(no_cnf);
    let yes = search_binary_formula(&positive, &mut budget);
    let no = search_binary_formula(&clauses, &mut budget);
    Some(match (yes, no) {
        (SatSearch::BudgetExhausted, _) | (_, SatSearch::BudgetExhausted) => {
            BinaryConstraintResult::BudgetExhausted
        }
        (SatSearch::Satisfiable, SatSearch::Unsatisfiable) => {
            BinaryConstraintResult::Entailed(true)
        }
        (SatSearch::Unsatisfiable, SatSearch::Satisfiable) => {
            BinaryConstraintResult::Entailed(false)
        }
        (SatSearch::Unsatisfiable, SatSearch::Unsatisfiable) => {
            BinaryConstraintResult::Inconsistent
        }
        _ => BinaryConstraintResult::Undetermined,
    })
}

// Independent of CNF compilation, DPLL, unit propagation and the implication
// graph: evaluate the original parsed formula trees under partial assignments.
fn partial_binary_value(
    formula: &GroupedBinaryFormula,
    assignment: &BTreeMap<BinaryScope, bool>,
) -> Option<bool> {
    fn fold_values(and: bool, values: impl Iterator<Item = Option<bool>>) -> Option<bool> {
        let mut unknown = false;
        for value in values {
            match value {
                Some(v) if v != and => return Some(!and),
                None => unknown = true,
                _ => {}
            }
        }
        if unknown {
            None
        } else {
            Some(and)
        }
    }
    let atom =
        |literal: &BinaryLiteral| assignment.get(&literal.scope).map(|v| *v == literal.value);
    match formula {
        GroupedBinaryFormula::Atom(literal) => atom(literal),
        GroupedBinaryFormula::Flat(and, literals) => fold_values(*and, literals.iter().map(atom)),
        GroupedBinaryFormula::Group(and, children) => fold_values(
            *and,
            children
                .iter()
                .map(|child| partial_binary_value(child, assignment)),
        ),
        GroupedBinaryFormula::Not(inner) => partial_binary_value(inner, assignment).map(|v| !v),
    }
}

fn collect_binary_scopes(formula: &GroupedBinaryFormula, scopes: &mut BTreeSet<BinaryScope>) {
    match formula {
        GroupedBinaryFormula::Atom(literal) => {
            scopes.insert(literal.scope.clone());
        }
        GroupedBinaryFormula::Flat(_, literals) => {
            scopes.extend(literals.iter().map(|literal| literal.scope.clone()))
        }
        GroupedBinaryFormula::Group(_, children) => {
            for child in children {
                collect_binary_scopes(child, scopes);
            }
        }
        GroupedBinaryFormula::Not(inner) => collect_binary_scopes(inner, scopes),
    }
}

/// Complete Boolean alternative inventory for Choice and ordinal Score.
/// An exact partition is checked independently of the observations, so a
/// partially overlapping set of descriptions cannot acquire a unique winner
/// merely because a particular observation happens to satisfy one of them.
pub(crate) fn compound_binary_options(
    records: &[&str],
    options: &[&str],
    expected_subject: Option<&str>,
) -> crate::quantity::SymbolicOptionProof {
    use crate::quantity::SymbolicOptionProof::*;
    if !(2..=8).contains(&options.len())
        || !options.iter().any(|option| option.contains(['(', ')']))
    {
        return NotApplicable;
    }
    let parse = |text: &str| {
        if text.len() > 1024
            || !text
                .trim()
                .trim_end_matches('.')
                .chars()
                .all(|c| c.is_alphanumeric() || c.is_whitespace() || matches!(c, '(' | ')'))
        {
            return None;
        }
        parse_binary_record_part(text.trim().trim_end_matches('.'), true)
    };
    let Some(queries) = options
        .iter()
        .map(|text| parse(text))
        .collect::<Option<Vec<_>>>()
    else {
        return NotApplicable;
    };
    if queries
        .iter()
        .all(|q| matches!(q, GroupedBinaryFormula::Atom(_)))
    {
        return NotApplicable;
    }
    let mut scopes = BTreeSet::new();
    for query in &queries {
        collect_binary_scopes(query, &mut scopes);
    }
    if !(2..=8).contains(&scopes.len()) {
        return NotApplicable;
    }
    // One explicit canonical identity per inventory. Do not interpret leading
    // zero aliases or different subject names as independent Boolean atoms.
    let subject = &scopes.first().expect("nonempty scopes").0;
    if !subject.last().is_some_and(|id| {
        id.bytes().all(|b| b.is_ascii_digit()) && (id.len() == 1 || !id.starts_with('0'))
    }) || scopes.iter().any(|scope| &scope.0 != subject)
    {
        return Unresolved;
    }
    if let Some(expected) = expected_subject {
        let tokens = tokens_of(expected);
        let tokens = if tokens
            .first()
            .is_some_and(|t| matches!(t.as_str(), "the" | "o" | "a" | "os" | "as"))
        {
            &tokens[1..]
        } else {
            &tokens[..]
        };
        if tokens != subject.as_slice() {
            return Unresolved;
        }
    }
    let scopes: Vec<_> = scopes.into_iter().collect();
    let mut worlds = Vec::new();
    for bits in 0..(1usize << scopes.len()) {
        let assignment: BTreeMap<_, _> = scopes
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, scope)| (scope, bits & (1 << i) != 0))
            .collect();
        let mut matches = queries
            .iter()
            .enumerate()
            .filter(|(_, q)| partial_binary_value(q, &assignment) == Some(true));
        let Some((winner, _)) = matches.next() else {
            return NotApplicable;
        };
        if matches.next().is_some() {
            return NotApplicable;
        }
        worlds.push((assignment, winner));
    }
    if (0..queries.len()).any(|i| !worlds.iter().any(|(_, winner)| *winner == i)) {
        return NotApplicable;
    }
    if !(1..=8).contains(&records.len()) {
        return Unresolved;
    }
    let Some(premises) = records
        .iter()
        .map(|text| parse(text))
        .collect::<Option<Vec<_>>>()
    else {
        return Unresolved;
    };
    // All premises must be about atoms already declared by the inventory.
    // Do not silently discard an unparsed clause or an unidentified entity.
    let mut observed = BTreeSet::new();
    for premise in &premises {
        collect_binary_scopes(premise, &mut observed);
    }
    if observed
        .iter()
        .any(|scope| scopes.binary_search(scope).is_err())
    {
        return Unresolved;
    }
    let mut winner = None;
    for (assignment, index) in worlds {
        if !premises
            .iter()
            .all(|p| partial_binary_value(p, &assignment) == Some(true))
        {
            continue;
        }
        if winner.is_some_and(|prior| prior != index) {
            return Unresolved;
        }
        winner = Some(index);
    }
    winner.map_or(Unresolved, Unique)
}

pub(crate) fn compound_binary_option_relation(record: &str, claim: &str) -> Option<bool> {
    if record.len() > 1024 || claim.len() > 1024 {
        return None;
    }
    match compound_binary_claim_result(record, claim)? {
        BinaryConstraintResult::Entailed(value) => Some(value),
        _ => None,
    }
}

/// Portable, bounded formalization. The verifier needs no ALR parser or
/// solver. Signed atom indices are one-based; operators are postfix.
pub(crate) fn portable_binary_formulas(records: &[&str], claim: &str) -> Option<serde_json::Value> {
    use serde_json::json;
    if !(2..=10).contains(&records.len()) {
        return None;
    }
    let (query, formulas) = parse_binary_records(records, claim)?;
    let mut scopes = BTreeSet::new();
    collect_binary_scopes(&query, &mut scopes);
    for formula in &formulas {
        collect_binary_scopes(formula, &mut scopes);
    }
    if scopes.is_empty() || scopes.len() > 12 {
        return None;
    }
    let indices: BTreeMap<_, _> = scopes
        .iter()
        .enumerate()
        .map(|(i, scope)| (scope.clone(), (i + 1) as i32))
        .collect();
    fn encode(
        formula: &GroupedBinaryFormula,
        indices: &BTreeMap<BinaryScope, i32>,
        out: &mut Vec<serde_json::Value>,
    ) {
        let literal = |lit: &BinaryLiteral| {
            json!(if lit.value {
                indices[&lit.scope]
            } else {
                -indices[&lit.scope]
            })
        };
        match formula {
            GroupedBinaryFormula::Atom(lit) => out.push(literal(lit)),
            GroupedBinaryFormula::Flat(and, lits) => {
                for (i, lit) in lits.iter().enumerate() {
                    out.push(literal(lit));
                    if i > 0 {
                        out.push(json!(if *and { "and" } else { "or" }));
                    }
                }
            }
            GroupedBinaryFormula::Group(and, children) => {
                for (i, child) in children.iter().enumerate() {
                    encode(child, indices, out);
                    if i > 0 {
                        out.push(json!(if *and { "and" } else { "or" }));
                    }
                }
            }
            GroupedBinaryFormula::Not(child) => {
                encode(child, indices, out);
                out.push(json!("not"));
            }
        }
    }
    let mut query_tokens = Vec::new();
    encode(&query, &indices, &mut query_tokens);
    let mut total = query_tokens.len();
    let mut start = 0;
    let mut grouped = Vec::new();
    for record in records {
        let count = record
            .trim()
            .trim_end_matches('.')
            .split(['.', ';'])
            .count();
        let mut tokens = Vec::new();
        for (i, formula) in formulas.get(start..start + count)?.iter().enumerate() {
            encode(formula, &indices, &mut tokens);
            if i > 0 {
                tokens.push(json!("and"));
            }
        }
        start += count;
        total += tokens.len();
        grouped.push(tokens);
    }
    if start != formulas.len() || total > 512 {
        return None;
    }
    let atoms: Vec<_> = scopes
        .iter()
        .map(|(subject, axis)| {
            let (positive, negative) = BINARY_STATES[*axis];
            json!({"subject":subject,"positive":positive,"negative":negative})
        })
        .collect();
    Some(json!({"atoms":atoms,"query":query_tokens,"records":grouped}))
}

/// Bit 0: a model refutes the query; bit 1: a model supports it. No model
/// means inconsistency. An exhausted search never certifies a conclusion.
fn enumerate_binary_models(
    premises: &[GroupedBinaryFormula],
    query: &GroupedBinaryFormula,
    scopes: &[BinaryScope],
    assignment: &mut BTreeMap<BinaryScope, bool>,
    budget: &mut usize,
) -> Option<u8> {
    *budget = budget.checked_sub(1)?;
    let mut unresolved = false;
    for premise in premises {
        match partial_binary_value(premise, assignment) {
            Some(false) => return Some(0),
            None => unresolved = true,
            Some(true) => {}
        }
    }
    if !unresolved {
        if let Some(value) = partial_binary_value(query, assignment) {
            return Some(if value { 2 } else { 1 });
        }
    }
    let scope = scopes
        .iter()
        .find(|scope| !assignment.contains_key(*scope))?;
    let mut models = 0;
    for value in [false, true] {
        assignment.insert(scope.clone(), value);
        let branch = enumerate_binary_models(premises, query, scopes, assignment, budget);
        assignment.remove(scope);
        models |= branch?;
        if models == 3 {
            break;
        }
    }
    Some(models)
}

/// A second bounded algorithm checks a proposed cross-record conclusion
/// directly on the formula trees. Parsing/identity are intentionally shared;
/// this checks logical semantics, not independent linguistic interpretation.
pub(crate) fn independently_verify_binary_records(
    records: &[&str],
    claim: &str,
    conclusion: bool,
) -> bool {
    if !(2..=10).contains(&records.len()) {
        return false;
    }
    let Some((query, premises)) = parse_binary_records(records, claim) else {
        return false;
    };
    let mut query_scopes = BTreeSet::new();
    collect_binary_scopes(&query, &mut query_scopes);
    let mut all = query_scopes.clone();
    for premise in &premises {
        collect_binary_scopes(premise, &mut all);
    }
    if all.len() > 256 {
        return false;
    }
    let scopes: Vec<_> = query_scopes
        .iter()
        .cloned()
        .chain(all.difference(&query_scopes).cloned())
        .collect();
    let models =
        enumerate_binary_models(&premises, &query, &scopes, &mut BTreeMap::new(), &mut 32768);
    models == Some(if conclusion { 2 } else { 1 })
}

/// Identify a sufficient inconsistent subset of original record indices.
/// This diagnostic is called only after the primary solver reports a conflict.
/// The independent enumerator must establish that no assignment satisfies
/// the complete set before any record can be removed. Exhaustion retains
/// records rather than falsely asserting a smaller conflict.
pub(crate) fn binary_conflict_record_indices(records: &[&str], claim: &str) -> Vec<usize> {
    if !(2..=10).contains(&records.len()) {
        return Vec::new();
    }
    let Some((query, formulas)) = parse_binary_records(records, claim) else {
        return Vec::new();
    };
    let mut scopes = BTreeSet::new();
    collect_binary_scopes(&query, &mut scopes);
    for formula in &formulas {
        collect_binary_scopes(formula, &mut scopes);
    }
    if scopes.len() > 256 {
        return Vec::new();
    }
    // Preserve the exact record boundaries of the parser. Each record can
    // contain multiple complete premises; removal always operates on the
    // whole record, never on a manufactured substring.
    let mut start = 0;
    let mut ranges = Vec::with_capacity(records.len());
    for record in records {
        let count = record
            .trim()
            .trim_end_matches('.')
            .split(['.', ';'])
            .count();
        ranges.push(start..start + count);
        start += count;
    }
    if start != formulas.len() {
        return Vec::new();
    }
    let scopes: Vec<_> = scopes.into_iter().collect();
    let mut budget = 32768;
    if enumerate_binary_models(
        &formulas,
        &query,
        &scopes,
        &mut BTreeMap::new(),
        &mut budget,
    ) != Some(0)
    {
        return Vec::new();
    }
    let mut retained: Vec<_> = (0..records.len()).collect();
    let mut order = retained.clone();
    order.sort_by(|&a, &b| records[a].cmp(records[b]));
    for candidate in order {
        if retained.len() <= 1 || budget == 0 {
            break;
        }
        let trial: Vec<_> = retained
            .iter()
            .copied()
            .filter(|&i| i != candidate)
            .collect();
        let subset: Vec<_> = trial
            .iter()
            .flat_map(|&i| formulas[ranges[i].clone()].iter().cloned())
            .collect();
        // Do not enumerate variables that no longer occur in this subset.
        let mut trial_scopes = BTreeSet::new();
        collect_binary_scopes(&query, &mut trial_scopes);
        for formula in &subset {
            collect_binary_scopes(formula, &mut trial_scopes);
        }
        let trial_scopes: Vec<_> = trial_scopes.into_iter().collect();
        if enumerate_binary_models(
            &subset,
            &query,
            &trial_scopes,
            &mut BTreeMap::new(),
            &mut budget,
        ) == Some(0)
        {
            retained = trial;
        }
    }
    retained
}

/// Verify the exact claimed inconsistent subset against a fully parsed
/// original record set. No query polarity is inferred from inconsistency.
pub(crate) fn verify_binary_conflict_subset(
    records: &[&str],
    claim: &str,
    indices: &[usize],
) -> bool {
    if !(2..=10).contains(&records.len())
        || indices.is_empty()
        || indices.iter().any(|&i| i >= records.len())
    {
        return false;
    }
    let selected: BTreeSet<_> = indices.iter().copied().collect();
    if selected.len() != indices.len() {
        return false;
    }
    let Some((query, formulas)) = parse_binary_records(records, claim) else {
        return false;
    };
    let mut start = 0;
    let mut subset = Vec::new();
    for (i, record) in records.iter().enumerate() {
        let count = record
            .trim()
            .trim_end_matches('.')
            .split(['.', ';'])
            .count();
        let Some(part) = formulas.get(start..start + count) else {
            return false;
        };
        if selected.contains(&i) {
            subset.extend_from_slice(part);
        }
        start += count;
    }
    if start != formulas.len() {
        return false;
    }
    let mut scopes = BTreeSet::new();
    collect_binary_scopes(&query, &mut scopes);
    for formula in &subset {
        collect_binary_scopes(formula, &mut scopes);
    }
    if scopes.len() > 256 {
        return false;
    }
    let scopes: Vec<_> = scopes.into_iter().collect();
    enumerate_binary_models(&subset, &query, &scopes, &mut BTreeMap::new(), &mut 32768) == Some(0)
}

/// A bounded single-record proof of an atomic binary claim. Unit propagation
/// and implication reachability prove consequences of explicit disjunctions. Reject
/// conflicting observations or unsatisfied clauses rather than infer from an
/// inconsistent premise set. No cross-record, correction or temporal inference.
/// The result is relative to the signed claim, not its unsigned predicate.
pub(crate) fn binary_disjunction_elimination(state: &str, claim: &str) -> Option<bool> {
    if !state
        .chars()
        .all(|c| c.is_alphanumeric() || c.is_whitespace() || matches!(c, '.' | ';'))
        || !claim
            .chars()
            .all(|c| c.is_alphanumeric() || c.is_whitespace() || c == '.')
    {
        return None;
    }
    let parts: Vec<_> = state
        .trim()
        .trim_end_matches('.')
        .split(['.', ';'])
        .map(str::trim)
        .collect();
    if !(2..=32).contains(&parts.len())
        || has_epistemic_uncertainty(claim)
        || explicit_state_query_window(claim).is_some()
    {
        return None;
    }
    let claim_tokens = tokens_of(claim);
    let claim = BinaryLiteral::from(&binary_clause(&claim_tokens)?);
    let mut known = BTreeMap::<BinaryScope, bool>::new();
    let mut disjunctions = Vec::new();
    for part in parts {
        let facts = clause_facts(part);
        if facts.source.is_some()
            || facts.correction
            || facts.temporal != "unspecified"
            || has_epistemic_uncertainty(part)
            || has_normative_condition(part)
        {
            return None;
        }
        if let Some(frames) = binary_disjunction_frames(part) {
            if frames.len() > 8 {
                return None;
            }
            let mut scopes = BTreeSet::new();
            let mut literals = Vec::new();
            for tokens in frames {
                let frame = binary_clause(&tokens)?;
                let literal = BinaryLiteral::from(&frame);
                if frame.negated || !scopes.insert(literal.scope.clone()) {
                    return None;
                }
                literals.push(literal);
            }
            disjunctions.push(literals);
        } else {
            if facts.modality != "asserted" {
                return None;
            }
            let literal = BinaryLiteral::from(&binary_clause(&facts.tokens)?);
            if known
                .insert(literal.scope, literal.value)
                .is_some_and(|old| old != literal.value)
            {
                return None;
            }
        }
    }
    if disjunctions.is_empty() || known.contains_key(&claim.scope) {
        return None;
    }
    // Each productive pass assigns at least one previously unknown scope.
    // Continue to a fixed point even after finding the query so a subsequent
    // contradiction cannot be hidden by premise order.
    loop {
        let before = known.len();
        for alternatives in &disjunctions {
            if alternatives
                .iter()
                .any(|literal| known.get(&literal.scope) == Some(&literal.value))
            {
                continue;
            }
            let mut unknown = alternatives
                .iter()
                .filter(|literal| !known.contains_key(&literal.scope));
            let remaining = unknown.next()?;
            if unknown.next().is_none() {
                known.insert(remaining.scope.clone(), remaining.value);
            }
        }
        if known.len() == before {
            break;
        }
    }
    // Preserve the exact 2-CNF solver for binary residuals. Wider clauses
    // use bounded SAT search; exhaustion never produces a symbolic proof.
    let mut residual = Vec::new();
    for alternatives in &disjunctions {
        if alternatives
            .iter()
            .any(|literal| known.get(&literal.scope) == Some(&literal.value))
        {
            continue;
        }
        let remaining: Vec<_> = alternatives
            .iter()
            .filter(|literal| !known.contains_key(&literal.scope))
            .cloned()
            .collect();
        residual.push(remaining);
    }
    const SAT_SEARCH_NODE_BUDGET: usize = 8192;
    let result = if residual.iter().all(|clause| clause.len() == 2) {
        let binary: Vec<_> = residual
            .into_iter()
            .map(|clause| (clause[0].clone(), clause[1].clone()))
            .collect();
        unresolved_binary_constraint_result(&binary, &known, &claim)
    } else {
        residual_cnf_constraint_result(&residual, &known, &claim, SAT_SEARCH_NODE_BUDGET)
    };
    match result {
        BinaryConstraintResult::Entailed(value) => Some(value),
        BinaryConstraintResult::Inconsistent
        | BinaryConstraintResult::Undetermined
        | BinaryConstraintResult::BudgetExhausted => None,
    }
}

/// Compare the identity and property of complete assertions in the closed
/// binary-state inventory, independently of their truth polarity.
pub(crate) fn binary_state_scope_matches(evidence: &str, claim: &str) -> Option<bool> {
    let evidence_tokens = tokens_of(evidence);
    let claim_tokens = tokens_of(claim);
    let evidence = binary_clause(&evidence_tokens)?;
    let claim = binary_clause(&claim_tokens)?;
    Some(evidence.subject == claim.subject && evidence.axis == claim.axis)
}

fn strict_binary_tokens(text: &str) -> Option<Vec<String>> {
    let text = text.trim();
    let text = text.strip_suffix('.').unwrap_or(text).trim();
    if text.len() > 4096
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
        || facts
            .tokens
            .iter()
            .any(|t| matches!(t.as_str(), "and" | "or" | "e" | "ou"))
    {
        return None;
    }
    Some(facts.tokens)
}

/// Compare complete binary states without folding participant names or
/// treating a different copula, time window or modality as equivalent.
/// None means the relation cannot be proved; Some(false) means opposition.
pub(crate) fn atomic_binary_state_relation(left: &str, right: &str) -> Option<bool> {
    fn surface_prefix(text: &str) -> Option<Vec<&str>> {
        if text.len() > 4096 {
            return None;
        }
        let text = text.trim();
        let text = text.strip_suffix('.').unwrap_or(text).trim_end();
        let mut words: Vec<_> = text.split_whitespace().collect();
        words.pop()?;
        words.retain(|word| !matches!(*word, "not" | "não"));
        // Require simple present copulas; no persistence or tense inference.
        if !matches!(words.last().copied(), Some("is" | "are" | "está" | "estão")) {
            return None;
        }
        Some(words)
    }
    if surface_prefix(left)? != surface_prefix(right)? {
        return None;
    }
    let a = strict_binary_tokens(left)?;
    let b = strict_binary_tokens(right)?;
    let a = binary_clause(&a)?;
    let b = binary_clause(&b)?;
    (a.subject == b.subject && a.axis == b.axis)
        .then_some((a.positive != a.negated) == (b.positive != b.negated))
}

pub(crate) fn atomic_binary_record_relation(record: &str, claim: &str) -> Option<bool> {
    let assertion =
        binary_assertion_then_question(record).map_or(record, |(assertion, _)| assertion);
    atomic_binary_state_relation(assertion, claim).or_else(|| {
        let statements = document_property_statements(record, claim)?;
        let mut values = statements
            .into_iter()
            .map(|s| atomic_binary_state_relation(s, claim));
        let first = values.next()??;
        values.all(|v| v == Some(first)).then_some(first)
    })
}

/// Only explicitly different numeric identifiers on the same kind of
/// subject qualify as independent background. Do not guess that two names,
/// aliases, modified nouns, or unparsed statements denote different things.
fn binary_foreign_identifier(record: &str, claim: &str) -> bool {
    let (Some(a), Some(b)) = (strict_binary_tokens(record), strict_binary_tokens(claim)) else {
        return false;
    };
    let (Some(a), Some(b)) = (binary_clause(&a), binary_clause(&b)) else {
        return false;
    };
    let (Some((id_a, prefix_a)), Some((id_b, prefix_b))) =
        (a.subject.split_last(), b.subject.split_last())
    else {
        return false;
    };
    // Canonical decimal IDs avoid treating leading-zero aliases
    // as separate entities. No arbitrary identifier normalization.
    let canonical_id =
        |id: &str| !id.is_empty() && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit());
    a.axis == b.axis
        && !prefix_a.is_empty()
        && prefix_a == prefix_b
        && id_a != id_b
        && canonical_id(id_a)
        && canonical_id(id_b)
}

/// Recognize a complete complementary pair before inspecting the evidence.
/// An unresolved proof must not be mistaken for an ordinary intent task.
pub(crate) fn atomic_binary_state_options(
    records: &[&str],
    options: &[&str],
) -> crate::quantity::SymbolicOptionProof {
    use crate::quantity::SymbolicOptionProof::*;
    let [left, right] = options else {
        return NotApplicable;
    };
    if atomic_binary_state_relation(left, right) != Some(false) {
        return NotApplicable;
    }
    if !(1..=8).contains(&records.len()) {
        return Unresolved;
    }
    let mut winner = None;
    for record in records {
        if binary_foreign_identifier(record, left) {
            continue;
        }
        let Some(first) = atomic_binary_record_relation(record, left) else {
            return Unresolved;
        };
        if atomic_binary_record_relation(record, right) != Some(!first) {
            return Unresolved;
        }
        let index = usize::from(!first);
        if winner.is_some_and(|prior| prior != index) {
            return Unresolved;
        }
        winner = Some(index);
    }
    winner.map_or(Unresolved, Unique)
}

/// Find an explicit pair of simultaneously asserted complementary states.
/// The result is only a conflict classification; the caller must validate
/// subject identity, evidence trust and overlapping temporal validity.
pub(crate) fn atomic_binary_conflict_indices(
    records: &[&str],
    options: &[&str],
) -> Option<Vec<usize>> {
    let [left, right] = options else {
        return None;
    };
    if atomic_binary_state_relation(left, right) != Some(false) || records.len() > 256 {
        return None;
    }
    let mut left_records = Vec::new();
    let mut right_records = Vec::new();
    for (index, record) in records.iter().enumerate() {
        if binary_foreign_identifier(record, left) {
            continue;
        }
        match atomic_binary_record_relation(record, left) {
            Some(true) => left_records.push(index),
            Some(false) => right_records.push(index),
            None => {}
        }
    }
    if left_records.is_empty() || right_records.is_empty() {
        return None;
    }
    let mut indices = left_records;
    indices.extend(right_records);
    indices.sort_unstable();
    indices.dedup();
    Some(indices)
}

use crate::quantity::{parse_unit_id, DecimalValue, QuantitativeVerdict, UnitFamily, UnitId};

type NumericBound = Option<DecimalValue>;
struct NumericIntervalFrame<'a> {
    scope: Vec<&'a str>,
    family: UnitFamily,
    lower: NumericBound,
    upper: NumericBound,
    observed: NumericBound,
}

#[derive(Debug)]
struct PropertyStatement {
    range: Range<usize>,
    identity: (String, String),
}

type ParsedPropertyDocument = Arc<Vec<PropertyStatement>>;

#[derive(Default)]
struct PropertyDocumentCache {
    bytes: usize,
    documents: HashMap<String, Option<ParsedPropertyDocument>>,
}

thread_local! {
    static PROPERTY_DOCUMENT_CACHE: RefCell<Option<PropertyDocumentCache>> = const { RefCell::new(None) };
}

/// Parsed source text is shared only during one synchronous Decisions request.
/// Nested evaluations get separate caches; no document survives scope exit.
pub(crate) struct PropertyDocumentScope(
    Option<PropertyDocumentCache>,
    std::marker::PhantomData<std::rc::Rc<()>>,
);

impl PropertyDocumentScope {
    pub(crate) fn enter() -> Self {
        Self(
            PROPERTY_DOCUMENT_CACHE
                .with(|cache| cache.replace(Some(PropertyDocumentCache::default()))),
            std::marker::PhantomData,
        )
    }
}

impl Drop for PropertyDocumentScope {
    fn drop(&mut self) {
        PROPERTY_DOCUMENT_CACHE.with(|cache| {
            cache.replace(self.0.take());
        });
    }
}

fn parse_property_document(record: &str) -> Option<ParsedPropertyDocument> {
    let mut statements = Vec::new();
    let mut start = 0;
    let boundaries = record
        .char_indices()
        .filter_map(|(i, c)| {
            (c == '.'
                && record[i + 1..]
                    .chars()
                    .next()
                    .is_some_and(char::is_whitespace))
            .then_some(i + 1)
        })
        .chain(std::iter::once(record.len()));
    for end in boundaries {
        let part = &record[start..end];
        let text = part.trim();
        let offset = start + (part.len() - part.trim_start().len());
        start = end;
        if text.is_empty() {
            continue;
        }
        if statements.len() == 64 {
            return None;
        }
        let identity = numbered_property_identity(text)?;
        if numeric_interval_frame(text).is_none()
            && atomic_binary_state_relation(text, text) != Some(true)
        {
            return None;
        }
        statements.push(PropertyStatement {
            range: offset..offset + text.len(),
            identity,
        });
    }
    (statements.len() > 1).then(|| Arc::new(statements))
}

fn parsed_property_document(record: &str) -> Option<ParsedPropertyDocument> {
    if let Some(hit) = PROPERTY_DOCUMENT_CACHE.with(|cache| {
        cache
            .borrow()
            .as_ref()
            .and_then(|cache| cache.documents.get(record).cloned())
    }) {
        return hit;
    }
    let parsed = parse_property_document(record);
    PROPERTY_DOCUMENT_CACHE.with(|cache| {
        if let Some(cache) = cache.borrow_mut().as_mut() {
            if cache.documents.len() < 32 && cache.bytes.saturating_add(record.len()) <= 256 * 1024
            {
                cache.bytes += record.len();
                cache.documents.insert(record.to_owned(), parsed.clone());
            }
        }
    });
    parsed
}

/// A lossless typed view of an explicitly structured document. Every sentence
/// must be a complete independently identified factual assertion. We never
/// promote a retrieval fragment, or silently discard an unparsed qualifier,
/// correction, alias, conditional or report. Decimal points are not separators.
pub(crate) fn document_property_statements<'a>(
    record: &'a str,
    claim: &str,
) -> Option<Vec<&'a str>> {
    #[cfg(feature = "research-decision-stage-profile")]
    let _stage = crate::decision_stage_profile::span("document_projection");
    if record.len() > 16 * 1024
        || !record.contains(". ")
        || record.contains(['"', '“', '”', '«', '»', '?', '!', ';', ':'])
    {
        return None;
    }
    let target = numbered_property_identity(claim)?;
    let canonical_kind = |name: &str| -> Option<String> {
        let (kind, id) = name.rsplit_once(' ')?;
        (!kind.is_empty()
            && !id.is_empty()
            && !id.starts_with('0')
            && id.bytes().all(|b| b.is_ascii_digit()))
        .then(|| kind.to_owned())
    };
    let target_kind = canonical_kind(&target.0)?;
    let mut selected = Vec::new();
    let parsed = parsed_property_document(record)?;
    for statement in parsed.iter() {
        let identity = &statement.identity;
        if identity == &target {
            selected.push(&record[statement.range.clone()]);
        } else if identity.0 == target.0 {
            // Distinct explicit property paths are separate axes, not
            // interchangeable words. Reject shared-head alias variants.
            let head = |s: &str| {
                s.split_whitespace()
                    .last()
                    .unwrap_or("")
                    .trim_end_matches('s')
                    .to_owned()
            };
            if head(&identity.1) == head(&target.1) {
                return None;
            }
        } else if canonical_kind(&identity.0).as_deref() != Some(target_kind.as_str()) {
            return None;
        }
    }
    Some(selected)
}

/// Conflict within a fully parsed document (not a contradiction guessed from
/// separate token windows). All observed statements retain the record scope.
pub(crate) fn document_property_conflict(record: &str, claim: &str) -> bool {
    let Some(statements) = document_property_statements(record, claim) else {
        return false;
    };
    if statements.len() < 2 {
        return false;
    }
    if let Some(target) = numeric_interval_frame(claim) {
        let values: Option<Vec<_>> = statements
            .iter()
            .map(|s| {
                let f = numeric_interval_frame(s)?;
                (f.scope == target.scope && f.family == target.family).then_some(f.observed?)
            })
            .collect();
        return values.is_some_and(|v| v.iter().any(|x| *x != v[0]));
    }
    let values: Vec<_> = statements
        .iter()
        .filter_map(|s| atomic_binary_state_relation(s, claim))
        .collect();
    values.len() == statements.len() && values.contains(&true) && values.contains(&false)
}

impl NumericIntervalFrame<'_> {
    fn contains_observation(&self, observed: DecimalValue) -> Option<bool> {
        use std::cmp::Ordering;
        let above = match self.lower {
            Some(lo) => observed.cmp_exact(&lo).ok()? != Ordering::Less,
            None => true,
        };
        let below = match self.upper {
            Some(hi) => observed.cmp_exact(&hi).ok()? == Ordering::Less,
            None => true,
        };
        Some(above && below)
    }
}
fn numeric_interval_number(raw: &str) -> Option<DecimalValue> {
    let unsigned = raw.strip_prefix('-').unwrap_or(raw);
    let mut parts = unsigned.split(['.', ',']);
    let whole = parts.next()?;
    if whole.is_empty() || !whole.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if let Some(frac) = parts.next() {
        // Three fractional digits can instead mean a thousands group.
        if !(1..=2).contains(&frac.len())
            || !frac.bytes().all(|c| c.is_ascii_digit())
            || parts.next().is_some()
        {
            return None;
        }
    }
    DecimalValue::from_str_exact(&raw.replace(',', ".")).ok()
}

/// Restrict interval arithmetic to exact finite unit conversions. The unit
/// token is explicit; unknown or ambiguous units must not become dimensionless.
fn numeric_interval_unit(raw: &str, absolute_temperature: bool) -> Option<UnitId> {
    if !matches!(
        raw,
        "seconds"
            | "minutes"
            | "hours"
            | "milliseconds"
            | "meters"
            | "kilometers"
            | "millimeters"
            | "centimeters"
            | "milímetros"
            | "centímetros"
            | "mm"
            | "cm"
            | "grams"
            | "kilograms"
            | "segundos"
            | "minutos"
            | "horas"
            | "milissegundos"
            | "metros"
            | "quilômetros"
            | "gramas"
            | "quilogramas"
            | "ms"
            | "kg"
            | "km"
            | "liters"
            | "liter"
            | "litres"
            | "litre"
            | "litros"
            | "litro"
            | "milliliters"
            | "milliliter"
            | "millilitres"
            | "millilitre"
            | "mililitros"
            | "mililitro"
            | "mL"
            | "ml"
            | "L"
            | "l"
            | "m³"
    ) && !(absolute_temperature
        && matches!(
            raw,
            "C" | "K" | "°C" | "°c" | "Celsius" | "celsius" | "Kelvin" | "kelvin"
        ))
    {
        return None;
    }
    let unit = parse_unit_id(raw, None);
    matches!(
        unit.family(),
        UnitFamily::Duration
            | UnitFamily::Mass
            | UnitFamily::Distance
            | UnitFamily::Temperature
            | UnitFamily::Volume
    )
    .then_some(unit)
}

fn numeric_interval_base(raw: &str, unit: UnitId) -> Option<DecimalValue> {
    let number = numeric_interval_number(raw)?;
    if number.mantissa < 0 && unit != UnitId::Celsius {
        return None;
    }
    unit.to_base(number).ok()
}
fn numeric_interval_frame(text: &str) -> Option<NumericIntervalFrame<'_>> {
    use std::cmp::Ordering;
    if text.len() > 4096 {
        return None;
    }
    let text = text.trim();
    let text = text.strip_suffix('.').unwrap_or(text).trim_end();
    let words: Vec<_> = text.split_whitespace().collect();
    let (article, copula) = match words.first().copied()? {
        "The" => ("The", "is"),
        "O" => ("O", "é"),
        "A" => ("A", "é"),
        _ => return None,
    };
    let i = words.iter().position(|w| *w == copula)?;
    if !(2..=8).contains(&i)
        || words[0] != article
        || !(i <= 6
            && words[1..i]
                .iter()
                .all(|w| w.chars().all(char::is_alphabetic))
            || numbered_property_scope(&words[1..i]))
    {
        return None;
    }
    let facts = clause_facts(text);
    if facts.modality != "asserted"
        || facts.temporal != "unspecified"
        || facts.source.is_some()
        || facts.correction
        || facts.has_anaphor
    {
        return None;
    }
    if words[1..i].iter().any(|w| {
        matches!(
            canonical(w).as_str(),
            "not"
                | "nao"
                | "and"
                | "or"
                | "e"
                | "ou"
                | "if"
                | "se"
                | "whether"
                | "than"
                | "que"
                | "is"
                | "are"
                | "was"
                | "were"
                | "esta"
                | "estava"
        )
    }) {
        return None;
    }
    let unit = *words.last()?;
    // An affine temperature conversion is valid for an absolute temperature,
    // not a temperature difference, increase, or an unrelated quantity in C/K.
    let absolute_temperature =
        matches!(canonical(words[1]).as_str(), "temperature" | "temperatura")
            && (i == 2
                || (numbered_property_scope(&words[1..i])
                    && matches!(canonical(words[2]).as_str(), "of" | "de" | "do" | "da")));
    let unit = numeric_interval_unit(unit, absolute_temperature)?;
    let family = unit.family();
    let convert = |value: &str| numeric_interval_base(value, unit);
    let suffix = words.get(i + 1..words.len().checked_sub(1)?)?;
    let (lower, upper, observed) = match (article, suffix) {
        (_, [n]) => (None, None, Some(convert(n)?)),
        ("The", ["less", "than", n] | ["below", n])
        | ("O" | "A", ["menor", "que", n] | ["abaixo", "de", n]) => (None, Some(convert(n)?), None),
        ("The", ["at", "least", n]) | ("O" | "A", ["pelo", "menos", n]) => {
            (Some(convert(n)?), None, None)
        }
        (
            "The",
            ["at", "least", lo, "and", "less", "than", hi]
            | ["at", "least", lo, "and", "below", hi],
        )
        | ("O" | "A", ["pelo", "menos", lo, "e", "menor", "que", hi]) => {
            (Some(convert(lo)?), Some(convert(hi)?), None)
        }
        (
            "The",
            ["at", "least", lo, lo_unit, "and", "less", "than", hi]
            | ["at", "least", lo, lo_unit, "and", "below", hi],
        )
        | ("O" | "A", ["pelo", "menos", lo, lo_unit, "e", "menor", "que", hi]) => {
            let lower_unit = numeric_interval_unit(lo_unit, absolute_temperature)?;
            if lower_unit.family() != family {
                return None;
            }
            (
                Some(numeric_interval_base(lo, lower_unit)?),
                Some(convert(hi)?),
                None,
            )
        }
        _ => return None,
    };
    if let (Some(lo), Some(hi)) = (lower, upper) {
        if lo.cmp_exact(&hi).ok()? != Ordering::Less {
            return None;
        }
    }
    Some(NumericIntervalFrame {
        scope: words[..=i].to_vec(),
        family,
        lower,
        upper,
        observed,
    })
}

/// Compare the same strict half-open interval frames used by Choice and Score.
/// None denotes a claim outside this grammar; Unknown denotes an applicable
/// claim with no proof. Neither lexical overlap nor a partially overlapping
/// interval establishes the proposition. Scope is exact, including copula.
pub(crate) fn atomic_numeric_interval_relation(
    evidence: &str,
    claim: &str,
) -> Option<QuantitativeVerdict> {
    use std::cmp::Ordering;
    use QuantitativeVerdict::*;
    // Fast rejection for the overwhelmingly common non-bound claims.
    if ![
        " is less than ",
        " is below ",
        " is at least ",
        " é menor que ",
        " é abaixo de ",
        " é pelo menos ",
    ]
    .iter()
    .any(|marker| claim.contains(marker))
    {
        return None;
    }
    let claim_text = claim;
    let claim = numeric_interval_frame(claim)?;
    if claim.observed.is_some() {
        return None;
    }
    let compare = |evidence: &str| -> Option<QuantitativeVerdict> {
        let evidence = numeric_interval_frame(evidence)?;
        if evidence.scope != claim.scope || evidence.family != claim.family {
            return None;
        }
        if let Some(value) = evidence.observed {
            return Some(if claim.contains_observation(value)? {
                True
            } else {
                False
            });
        }
        let within_lower = match (evidence.lower, claim.lower) {
            (_, None) => true,
            (Some(a), Some(b)) => a.cmp_exact(&b).ok()? != Ordering::Less,
            (None, Some(_)) => false,
        };
        let within_upper = match (evidence.upper, claim.upper) {
            (_, None) => true,
            (Some(a), Some(b)) => a.cmp_exact(&b).ok()? != Ordering::Greater,
            (None, Some(_)) => false,
        };
        if within_lower && within_upper {
            return Some(True);
        }
        // The exclusive upper endpoint never intersects an equal inclusive
        // lower endpoint, so equality here proves disjointness as well.
        for (upper, lower) in [(evidence.upper, claim.lower), (claim.upper, evidence.lower)] {
            if let (Some(hi), Some(lo)) = (upper, lower) {
                if hi.cmp_exact(&lo).ok()? != Ordering::Greater {
                    return Some(False);
                }
            }
        }
        Some(Unknown)
    };
    if let Some(value) = compare(evidence) {
        return Some(value);
    }
    let Some(statements) = document_property_statements(evidence, claim_text) else {
        return Some(Unknown);
    };
    if document_property_conflict(evidence, claim_text) {
        return Some(ConflictingEvidence);
    }
    let mut relations = statements.into_iter().map(compare);
    let first = relations.next().flatten().unwrap_or(Unknown);
    Some(if relations.all(|v| v == Some(first)) {
        first
    } else {
        Unknown
    })
}

/// Prove a unique level in a complete partition of one explicitly named
/// measurement. Intervals are lower-inclusive and upper-exclusive, with
/// unbounded outer levels. Keep locale and unit handling deliberately narrow.
pub(crate) fn atomic_numeric_interval_options(
    records: &[&str],
    levels: &[&str],
) -> crate::quantity::SymbolicOptionProof {
    use crate::quantity::SymbolicOptionProof::*;

    if !(2..=10).contains(&levels.len()) {
        return NotApplicable;
    }
    let Some(bands): Option<Vec<_>> = levels
        .iter()
        .map(|level| numeric_interval_frame(level))
        .collect()
    else {
        return NotApplicable;
    };
    let first = &bands[0];
    if bands
        .iter()
        .any(|b| b.scope != first.scope || b.family != first.family || b.observed.is_some())
    {
        return NotApplicable;
    }
    // Walk the partition by exact boundary equality, independent of rubric order.
    let mut visited = vec![false; bands.len()];
    let mut lower = None;
    for step in 0..bands.len() {
        let mut next = bands
            .iter()
            .enumerate()
            .filter(|(i, b)| !visited[*i] && b.lower == lower);
        let Some((idx, band)) = next.next() else {
            return NotApplicable;
        };
        if next.next().is_some() || (band.upper.is_none() != (step + 1 == bands.len())) {
            return NotApplicable;
        }
        visited[idx] = true;
        lower = band.upper;
    }
    let resolve = || -> Option<usize> {
        if !(1..=8).contains(&records.len()) {
            return None;
        }
        // A single asserted interval can prove a level without revealing an
        // exact measurement. Require entailment of the winner and disjointness
        // from every rival; overlapping bands cannot justify a selection.
        // Multiple observations retain the existing exact-agreement guard.
        let mut projected = Vec::new();
        for record in records {
            if numeric_interval_frame(record).is_some() {
                projected.push(*record);
            } else {
                let statements = document_property_statements(record, levels[0])?;
                if statements.is_empty() {
                    return None;
                }
                projected.extend(statements);
            }
        }
        let records = projected.as_slice();
        if let [record] = records {
            let frame = numeric_interval_frame(record)?;
            if frame.observed.is_none() {
                let mut winner = None;
                for (idx, level) in levels.iter().enumerate() {
                    match atomic_numeric_interval_relation(record, level)? {
                        QuantitativeVerdict::True if winner.is_none() => winner = Some(idx),
                        QuantitativeVerdict::False => {}
                        _ => return None,
                    }
                }
                return winner;
            }
        }
        let observed = numeric_interval_frame(records[0])?.observed?;
        for record in records {
            let other = numeric_interval_frame(record)?;
            if other.scope != first.scope
                || other.family != first.family
                || other.observed != Some(observed)
            {
                return None;
            }
        }
        let mut winner = None;
        for (idx, band) in bands.iter().enumerate() {
            if band.contains_observation(observed)? {
                if winner.is_some() {
                    return None;
                }
                winner = Some(idx);
            }
        }
        winner
    };
    resolve().map_or(Unresolved, Unique)
}

#[cfg(test)]
pub(crate) fn atomic_numeric_interval_level(records: &[&str], levels: &[&str]) -> Option<usize> {
    match atomic_numeric_interval_options(records, levels) {
        crate::quantity::SymbolicOptionProof::Unique(index) => Some(index),
        _ => None,
    }
}

#[cfg(test)]
#[test]
fn property_document_cache_preserves_source_offsets_and_request_isolation() {
    let text = "  O volume do Frasco 882 é 2 litros.   O volume do Frasco 881 é 3 litros. ";
    let claim = "O volume do Frasco 881 é pelo menos 2 litros";
    let uncached = document_property_statements(text, claim).unwrap();
    assert_eq!(uncached, vec!["O volume do Frasco 881 é 3 litros."]);
    {
        let _scope = PropertyDocumentScope::enter();
        assert_eq!(
            document_property_statements(text, claim),
            Some(uncached.clone())
        );
        assert_eq!(
            document_property_statements(text, claim),
            Some(uncached.clone())
        );
        PROPERTY_DOCUMENT_CACHE
            .with(|cache| assert_eq!(cache.borrow().as_ref().unwrap().documents.len(), 1));
        {
            let _inner = PropertyDocumentScope::enter();
            PROPERTY_DOCUMENT_CACHE
                .with(|cache| assert!(cache.borrow().as_ref().unwrap().documents.is_empty()));
            assert_eq!(
                document_property_statements(text, claim),
                Some(uncached.clone())
            );
        }
        PROPERTY_DOCUMENT_CACHE
            .with(|cache| assert_eq!(cache.borrow().as_ref().unwrap().documents.len(), 1));
    }
    PROPERTY_DOCUMENT_CACHE.with(|cache| assert!(cache.borrow().is_none()));
    assert_eq!(document_property_statements(text, claim), Some(uncached));
}

#[cfg(test)]
#[test]
fn volume_document_relations_preserve_units_scope_and_conflicts() {
    use crate::quantity::SymbolicOptionProof::*;
    let claims = [
        "The volume of Flask 712 is below 2 liters",
        "The volume of Flask 712 is at least 2 liters",
    ];
    let doc="The volume of Flask 713 is 5 liters. The volume of Flask 712 is 2500 mL. The valve of Flask 712 is open.";
    assert_eq!(atomic_numeric_interval_options(&[doc], &claims), Unique(1));
    assert_eq!(
        atomic_numeric_interval_relation(doc, claims[1]),
        Some(QuantitativeVerdict::True)
    );
    assert_eq!(
        atomic_numeric_interval_relation(doc, claims[0]),
        Some(QuantitativeVerdict::False)
    );
    assert_eq!(
        atomic_binary_record_relation(doc, "The valve of Flask 712 is open"),
        Some(true)
    );
    for text in [
        "The volume of Flask 713 is 5 liters. Possibly the volume of Flask 712 is 2500 mL.",
        "The volume of Flask 0712 is 2 liters. The volume of Flask 712 is 2500 mL.",
        "The volume of Flask 712 is 2500 kg. The volume of Flask 713 is 5 liters.",
        "The volume of Flask 712 is 2500 mL. This reading was later corrected.",
    ] {
        assert_eq!(
            atomic_numeric_interval_options(&[text], &claims),
            Unresolved,
            "{text}"
        );
    }
    let conflict = "The volume of Flask 712 is 2.5 liters. The volume of Flask 712 is 1500 mL.";
    assert!(document_property_conflict(conflict, claims[1]));
    assert_eq!(
        atomic_numeric_interval_relation(conflict, claims[1]),
        Some(QuantitativeVerdict::ConflictingEvidence)
    );
    assert_eq!(analyze(conflict, claims[1]).outcome().0, "conflicting");
    let pt = [
        "O volume do Frasco 712 é menor que 2 litros",
        "O volume do Frasco 712 é pelo menos 2 litros",
    ];
    assert_eq!(
        atomic_numeric_interval_options(
            &["O volume do Frasco 713 é 1 litro. O volume do Frasco 712 é 2500 ml."],
            &pt
        ),
        Unique(1)
    );
}

#[cfg(test)]
#[test]
fn interval_endpoints_keep_independent_exact_units() {
    use crate::quantity::SymbolicOptionProof::*;
    let bounds = [
        "The length of Cable 682 is below 1000 meters",
        "The length of Cable 682 is at least 1000 meters and below 2 km",
        "The length of Cable 682 is at least 2 km",
    ];
    assert_eq!(
        atomic_numeric_interval_options(&["The length of Cable 682 is 1.5 km"], &bounds),
        Unique(1)
    );
    assert_eq!(
        atomic_numeric_interval_options(&["The length of Cable 682 is 2000 meters"], &bounds),
        Unique(2)
    );
    assert!(
        numeric_interval_frame("The length of Cable 682 is at least 1000 kg and below 2 km")
            .is_none()
    );
    assert!(numeric_interval_frame(
        "The length of Cable 682 is at least 3 km and below 2000 meters"
    )
    .is_none());
    let pt = [
        "O tempo da Prensa 682 é menor que 2 segundos",
        "O tempo da Prensa 682 é pelo menos 2000 ms e menor que 3 segundos",
        "O tempo da Prensa 682 é pelo menos 3 segundos",
    ];
    assert_eq!(
        atomic_numeric_interval_options(&["O tempo da Prensa 682 é 2500 ms"], &pt),
        Unique(1)
    );
}

#[cfg(test)]
#[test]
fn numbered_relational_properties_preserve_roles_and_exact_units() {
    use crate::quantity::SymbolicOptionProof::*;
    let en = [
        "The cover of Kiln 712 is closed",
        "The cover of Kiln 712 is open",
    ];
    assert_eq!(atomic_binary_state_options(&[en[1]], &en), Unique(1));
    assert_eq!(
        atomic_binary_state_options(&["The cover of Kiln 713 is open"], &en),
        Unresolved
    );
    assert_eq!(
        atomic_binary_state_options(&["The cover of Kiln 0712 is open"], &en),
        Unresolved
    );
    assert_eq!(
        atomic_binary_state_options(&["The inlet of Kiln 712 is open"], &en),
        Unresolved
    );
    assert_eq!(
        atomic_binary_state_options(&["The cover of Kiln 712 may be open"], &en),
        Unresolved
    );
    let pt = [
        "A tampa do forno 712 está fechada",
        "A tampa do forno 712 está aberta",
    ];
    assert_eq!(atomic_binary_state_options(&[pt[1]], &pt), Unique(1));
    assert_eq!(
        atomic_binary_state_options(&["A tampa do forno 713 está aberta"], &pt),
        Unresolved
    );

    let temp = [
        "The temperature of Freezer 712 is below -5 C",
        "The temperature of Freezer 712 is at least -5 Celsius",
    ];
    assert_eq!(
        atomic_numeric_interval_options(
            &["The temperature of Freezer 712 is 268.15 kelvin"],
            &temp
        ),
        Unique(1)
    );
    assert_eq!(
        atomic_numeric_interval_options(&["The temperature of Freezer 712 is -5.01 °C"], &temp),
        Unique(0)
    );
    assert_eq!(
        atomic_numeric_interval_options(&["The temperature of Freezer 713 is -6 C"], &temp),
        Unresolved
    );
    assert_eq!(
        atomic_numeric_interval_options(
            &[
                "The temperature of Freezer 712 is -5 Celsius",
                "The temperature of Freezer 712 is -6 Celsius"
            ],
            &temp
        ),
        Unresolved
    );
    assert!(
        numeric_interval_frame("The temperature difference of Freezer 712 is 10 kelvin").is_none()
    );
    assert!(numeric_interval_frame("The charge of Battery 712 is 10 C").is_none());
    assert!(numeric_interval_frame("The temperature of Freezer 0712 is -5 C").is_none());
}

#[cfg(test)]
#[test]
fn binary_options_isolate_explicit_numeric_subject_ids() {
    use crate::quantity::SymbolicOptionProof::*;
    let options = ["The sensor 42 is inactive", "The sensor 42 is active"];
    let foreign = "The sensor 43 is inactive";
    assert_eq!(
        atomic_binary_state_options(&[foreign, options[1]], &options),
        Unique(1)
    );
    assert_eq!(
        atomic_binary_state_options(&[foreign, options[0]], &options),
        Unique(0)
    );
    assert_eq!(
        atomic_binary_state_options(&[foreign], &options),
        Unresolved
    );
    assert_eq!(
        atomic_binary_state_options(&[foreign, options[0], options[1]], &options),
        Unresolved
    );
    for ambiguous in [
        "The sensor 042 is inactive",
        "The sensor is inactive",
        "The sensor 43 is inactive?",
        "The sensor 43 was inactive",
        "The sensor 43 is inactive. The sensor 42 is inactive.",
    ] {
        assert_eq!(
            atomic_binary_state_options(&[options[1], ambiguous], &options),
            Unresolved,
            "{ambiguous}"
        );
    }
    let pt = ["O sensor 42 está inativo", "O sensor 42 está ativo"];
    assert_eq!(
        atomic_binary_state_options(&["O sensor 43 está inativo", pt[1]], &pt),
        Unique(1)
    );
}

/// Within the existing closed binary-state vocabulary, a negated opposite
/// predicate has the same value. Restrict this shortcut to one whole asserted
/// frame on each side, never a fragment, temporal or reported statement.
pub(crate) fn atomic_binary_negated_opposite(evidence: &str, claim: &str) -> bool {
    let Some(left) = strict_binary_tokens(evidence) else {
        return false;
    };
    let Some(right) = strict_binary_tokens(claim) else {
        return false;
    };
    let (Some(left), Some(right)) = (binary_clause(&left), binary_clause(&right)) else {
        return false;
    };
    left.subject == right.subject
        && left.axis == right.axis
        && left.positive != right.positive
        && left.negated != right.negated
}

// Base, simple past, past participle. Keep morphology in the predicate slot.
const IRREGULAR_ACTION_FORMS: &[(&str, &str, &str)] = &[
    ("lend", "lent", "lent"),
    ("send", "sent", "sent"),
    ("buy", "bought", "bought"),
    ("sell", "sold", "sold"),
    ("give", "gave", "given"),
    ("take", "took", "taken"),
    ("find", "found", "found"),
    ("bring", "brought", "brought"),
    ("catch", "caught", "caught"),
    ("build", "built", "built"),
    ("choose", "chose", "chosen"),
    ("break", "broke", "broken"),
    ("draw", "drew", "drawn"),
    ("throw", "threw", "thrown"),
    ("tear", "tore", "torn"),
    ("steal", "stole", "stolen"),
];

// Explicitly enumerated regular event predicates. Avoid guessing stems from
// arbitrary nouns, adjectives, stative verbs or suffixes in untrusted text.
const REGULAR_ACTION_FORMS: &[(&str, &str, &str)] = &[
    ("inspect", "inspected", "inspected"),
    ("repair", "repaired", "repaired"),
    ("install", "installed", "installed"),
    ("remove", "removed", "removed"),
    ("replace", "replaced", "replaced"),
    ("collect", "collected", "collected"),
    ("deliver", "delivered", "delivered"),
    ("transport", "transported", "transported"),
    ("return", "returned", "returned"),
    ("transfer", "transferred", "transferred"),
    ("ship", "shipped", "shipped"),
    ("assemble", "assembled", "assembled"),
    ("paint", "painted", "painted"),
    ("clean", "cleaned", "cleaned"),
];

// PT-BR event forms are listed explicitly. The participle variants preserve
// gender/number agreement instead of treating any -ado/-ido suffix as proof.
// Tuple: predicate, active preterite, masc.sg, fem.sg, masc.pl, fem.pl.
const PT_ACTION_FORMS: &[(&str, &str, &str, &str, &str, &str)] = &[
    (
        "inspect",
        "inspecionou",
        "inspecionado",
        "inspecionada",
        "inspecionados",
        "inspecionadas",
    ),
    (
        "repair",
        "reparou",
        "reparado",
        "reparada",
        "reparados",
        "reparadas",
    ),
    (
        "install",
        "instalou",
        "instalado",
        "instalada",
        "instalados",
        "instaladas",
    ),
    (
        "remove",
        "removeu",
        "removido",
        "removida",
        "removidos",
        "removidas",
    ),
    (
        "replace",
        "substituiu",
        "substituido",
        "substituida",
        "substituidos",
        "substituidas",
    ),
    (
        "collect",
        "coletou",
        "coletado",
        "coletada",
        "coletados",
        "coletadas",
    ),
    (
        "transport",
        "transportou",
        "transportado",
        "transportada",
        "transportados",
        "transportadas",
    ),
    (
        "return",
        "retornou",
        "retornado",
        "retornada",
        "retornados",
        "retornadas",
    ),
    (
        "transfer",
        "transferiu",
        "transferido",
        "transferida",
        "transferidos",
        "transferidas",
    ),
    (
        "send", "enviou", "enviado", "enviada", "enviados", "enviadas",
    ),
    (
        "assemble", "montou", "montado", "montada", "montados", "montadas",
    ),
    (
        "paint", "pintou", "pintado", "pintada", "pintados", "pintadas",
    ),
];

#[derive(PartialEq, Eq)]
struct PortugueseAction {
    actor: Vec<String>,
    object: Vec<String>,
    predicate: &'static str,
    negated: bool,
}

fn portuguese_action_phrase(words: &[&str]) -> Option<()> {
    if !(2..=4).contains(&words.len())
        || !matches!(words[0], "o" | "a" | "os" | "as")
        || words[1..].iter().any(|word| {
            !word.chars().all(char::is_alphabetic)
                || matches!(
                    *word,
                    "de" | "do"
                        | "da"
                        | "dos"
                        | "das"
                        | "em"
                        | "no"
                        | "na"
                        | "nos"
                        | "nas"
                        | "para"
                        | "por"
                        | "pelo"
                        | "pela"
                        | "pelos"
                        | "pelas"
                        | "com"
                        | "sem"
                        | "e"
                        | "ou"
                        | "mas"
                        | "nao"
                        | "nunca"
                        | "todo"
                        | "toda"
                        | "todos"
                        | "todas"
                        | "algum"
                        | "alguma"
                        | "qualquer"
                        | "se"
                        | "caso"
                        | "quando"
                        | "antes"
                        | "depois"
                )
        })
    {
        return None;
    }
    Some(())
}

fn portuguese_article_class(article: &str) -> Option<u8> {
    match article {
        "o" => Some(0),
        "a" => Some(1),
        "os" => Some(2),
        "as" => Some(3),
        _ => None,
    }
}

fn portuguese_action(text: &str) -> Option<PortugueseAction> {
    // Reject other languages before computing clause metadata. Keep the
    // original surface for participant identity; fold only grammar tokens.
    let text = text.trim();
    let surface = text.strip_suffix('.').unwrap_or(text);
    let first = surface.split_whitespace().next()?;
    if !["o", "a", "os", "as"]
        .iter()
        .any(|article| first.eq_ignore_ascii_case(article))
    {
        return None;
    }
    if surface.len() > 4096 || !surface.chars().all(|ch| ch.is_alphabetic() || ch == ' ') {
        return None;
    }
    let original = surface.to_lowercase();
    let original_words: Vec<_> = original.split_whitespace().collect();
    if !matches!(
        original_words.first().copied(),
        Some("o" | "a" | "os" | "as")
    ) {
        return None;
    }
    let facts = clause_facts(text);
    if facts.modality != "asserted"
        || facts.temporal != "unspecified"
        || facts.source.is_some()
        || facts.correction
        || facts.has_anaphor
    {
        return None;
    }
    let folded = fold_text(surface);
    let words: Vec<_> = folded.split_whitespace().collect();
    if words.len() < 4 || words.len() > 12 || words.len() != original_words.len() {
        return None;
    }

    // Active: [article + actor] [não] verb [article + object].
    for &(predicate, active, _, _, _, _) in PT_ACTION_FORMS {
        if let Some(index) = words.iter().position(|word| *word == active) {
            let negated = index > 0 && words[index - 1] == "nao";
            let actor_end = index - usize::from(negated);
            portuguese_action_phrase(&words[..actor_end])?;
            portuguese_action_phrase(&words[index + 1..])?;
            // The active lexicon contains singular preterites only.
            if portuguese_article_class(words[0])? >= 2 {
                return None;
            }
            let actor = original_words[..actor_end]
                .iter()
                .map(|word| (*word).to_string())
                .collect();
            let object = original_words[index + 1..]
                .iter()
                .map(|word| (*word).to_string())
                .collect();
            return Some(PortugueseAction {
                actor,
                object,
                predicate,
                negated,
            });
        }
    }

    // Passive: [article + object] [não] foi participle por [article + actor].
    let auxiliary_index = words
        .iter()
        .position(|word| matches!(*word, "foi" | "foram"))?;
    // In PT-BR, negation precedes the auxiliary: "não foi inspecionada".
    let negated = auxiliary_index > 0 && words[auxiliary_index - 1] == "nao";
    let object_end = auxiliary_index - usize::from(negated);
    let object_words = &words[..object_end];
    let participle_index = auxiliary_index + 1;
    let participle = *words.get(participle_index)?;
    let preposition = *words.get(participle_index + 1)?;
    let actor_article = match preposition {
        "pelo" => "o",
        "pela" => "a",
        "pelos" => "os",
        "pelas" => "as",
        _ => return None,
    };
    let mut actor_words = vec![actor_article];
    actor_words.extend_from_slice(words.get(participle_index + 2..)?);
    portuguese_action_phrase(object_words)?;
    portuguese_action_phrase(&actor_words)?;
    let object = original_words[..object_end]
        .iter()
        .map(|word| (*word).to_string())
        .collect();
    let actor = std::iter::once(actor_article)
        .chain(original_words[participle_index + 2..].iter().copied())
        .map(str::to_string)
        .collect();
    let object_class = portuguese_article_class(object_words[0])?;
    let expected_auxiliary = if object_class >= 2 { "foram" } else { "foi" };
    if words[auxiliary_index] != expected_auxiliary {
        return None;
    }
    let predicate =
        PT_ACTION_FORMS
            .iter()
            .find_map(|&(predicate, _, masc_sg, fem_sg, masc_pl, fem_pl)| {
                let expected = [masc_sg, fem_sg, masc_pl, fem_pl][object_class as usize];
                (participle == expected).then_some(predicate)
            })?;
    Some(PortugueseAction {
        actor,
        object,
        predicate,
        negated,
    })
}

fn portuguese_action_relation(evidence: &str, claim: &str) -> Option<(bool, bool)> {
    let evidence = portuguese_action(evidence)?;
    let claim = portuguese_action(claim)?;
    (evidence.actor == claim.actor
        && evidence.object == claim.object
        && evidence.predicate == claim.predicate)
        .then_some((evidence.negated == claim.negated, evidence.negated))
}

/// A short active event with an indefinite participant or invalid subject
/// agreement cannot ground a definite event claim. Restrict this veto to the
/// same explicit predicate and simple participant spans; other constructions
/// remain eligible for the general semantic engine.
pub(crate) fn portuguese_action_scope_unverified(evidence: &str, claim: &str) -> bool {
    let evidence = evidence.trim();
    let surface = evidence.strip_suffix('.').unwrap_or(evidence);
    let Some(first) = surface.split_whitespace().next() else {
        return false;
    };
    if !["o", "a", "os", "as", "um", "uma", "uns", "umas"]
        .iter()
        .any(|a| first.eq_ignore_ascii_case(a))
        || surface.len() > 4096
        || !surface.chars().all(|c| c.is_alphabetic() || c == ' ')
    {
        return false;
    }
    let Some(target) = portuguese_action(claim) else {
        return false;
    };
    let folded = fold_text(surface);
    let words: Vec<_> = folded.split_whitespace().collect();
    let Some(index) = words.iter().position(|word| {
        PT_ACTION_FORMS
            .iter()
            .any(|&(predicate, active, _, _, _, _)| {
                predicate == target.predicate && *word == active
            })
    }) else {
        return false;
    };
    let actor_end = index - usize::from(index > 0 && words[index - 1] == "nao");
    let actor = &words[..actor_end];
    let object = &words[index + 1..];
    fn normalized_phrase(words: &[&str]) -> Option<bool> {
        let article = *words.first()?;
        let definite = match article {
            "um" => "o",
            "uma" => "a",
            "uns" => "os",
            "umas" => "as",
            other => other,
        };
        let mut normalized = words.to_vec();
        normalized[0] = definite;
        portuguese_action_phrase(&normalized)?;
        Some(article != definite)
    }
    let (Some(actor_indefinite), Some(object_indefinite)) =
        (normalized_phrase(actor), normalized_phrase(object))
    else {
        return false;
    };
    actor_indefinite || object_indefinite || matches!(actor[0], "os" | "as")
}

#[derive(PartialEq, Eq)]
struct CertificateStatus {
    entity: String,
    certificate: Vec<String>,
    active: bool,
}

/// Parse only explicit vendor/certificate lifecycle statements. An expiry is
/// negative evidence for current active status, never a generic negative for
/// a different vendor, certificate family, or conditional question.
fn certificate_status(text: &str) -> Option<CertificateStatus> {
    let facts = clause_facts(text);
    if facts.modality != "asserted"
        || facts.temporal != "unspecified"
        || facts.source.is_some()
        || facts.correction
        || facts.has_anaphor
    {
        return None;
    }
    let folded = fold_text(text.trim());
    let surface = folded.strip_suffix('.').unwrap_or(&folded);
    if surface.is_empty()
        || surface.len() > 4096
        || !surface.chars().all(|ch| ch.is_alphanumeric() || ch == ' ')
    {
        return None;
    }
    let words: Vec<_> = surface.split_whitespace().collect();
    let cert_end = words.iter().position(|word| *word == "certification")?;
    if cert_end == 0 || cert_end + 1 > words.len() {
        return None;
    }
    let vendor_id = |word: &str| {
        word.len() >= 2
            && word.chars().all(|ch| ch.is_ascii_alphanumeric())
            && word.chars().any(|ch| ch.is_ascii_digit())
    };
    let valid_certificate = |phrase: &[&str]| {
        (2..=5).contains(&phrase.len())
            && phrase.iter().all(|word| {
                word.chars().all(|ch| ch.is_alphanumeric())
                    && !matches!(*word, "and" | "or" | "not" | "active" | "expired")
            })
    };
    let (entity, certificate, active) = if words.len() >= 7
        && words[0] == "vendor"
        && vendor_id(words[1])
        && words[2..4] == ["holds", "active"]
        && cert_end + 1 == words.len()
    {
        (
            vec![words[0].to_string(), words[1].to_string()],
            &words[4..cert_end],
            true,
        )
    } else if words.len() >= 8
        && words[0] == "vendor"
        && vendor_id(words[1])
        && words[2..6] == ["does", "not", "hold", "active"]
        && cert_end + 1 == words.len()
    {
        (
            vec![words[0].to_string(), words[1].to_string()],
            &words[6..cert_end],
            false,
        )
    } else if words.len() >= 10
        && words[0] == "vendor"
        && vendor_id(words[1])
        && (words[cert_end + 1..] == ["expired", "and", "is", "no", "longer", "active"]
            || words[cert_end + 1..] == ["has", "expired", "and", "is", "no", "longer", "active"])
    {
        (
            vec![words[0].to_string(), words[1].to_string()],
            &words[2..cert_end],
            false,
        )
    } else if words.len() >= 9
        && words[0] == "active"
        && words[cert_end + 1..].len() == 5
        && words[cert_end + 1..cert_end + 4] == ["is", "held", "by"]
        && words[cert_end + 4] == "vendor"
        && vendor_id(words[cert_end + 5])
    {
        // Kept below as an explicit, fixed passive pattern to avoid accepting
        // an arbitrary trailing entity or extra qualifier.
        (
            vec![
                words[cert_end + 4].to_string(),
                words[cert_end + 5].to_string(),
            ],
            &words[1..cert_end],
            true,
        )
    } else {
        return None;
    };
    if !valid_certificate(certificate) {
        return None;
    }
    Some(CertificateStatus {
        entity: entity.join(" "),
        certificate: certificate.iter().map(|word| (*word).to_string()).collect(),
        active,
    })
}

pub(crate) fn atomic_certificate_status_relation(
    evidence: &str,
    claim: &str,
) -> Option<(bool, bool)> {
    let evidence = certificate_status(evidence)?;
    let claim = certificate_status(claim)?;
    (evidence.entity == claim.entity && evidence.certificate == claim.certificate)
        .then_some((evidence.active == claim.active, !evidence.active))
}

pub(crate) fn atomic_certificate_status_options(
    records: &[&str],
    options: &[&str],
) -> crate::quantity::SymbolicOptionProof {
    use crate::quantity::SymbolicOptionProof::*;
    let [left, right] = options else {
        return NotApplicable;
    };
    let Some((false, left_negated)) = atomic_certificate_status_relation(left, right) else {
        return NotApplicable;
    };
    let Some((false, right_negated)) = atomic_certificate_status_relation(right, left) else {
        return NotApplicable;
    };
    if left_negated == right_negated {
        return NotApplicable;
    }
    if !(1..=8).contains(&records.len()) {
        return Unresolved;
    }
    let (negative, negative_index) = if left_negated {
        (*left, 0)
    } else {
        (*right, 1)
    };
    let Some(target) = certificate_status(negative) else {
        return Unresolved;
    };
    let mut winner = None;
    for record in records {
        let Some(fact) = certificate_status(record) else {
            return Unresolved;
        };
        // An explicitly different vendor cannot refute or establish this
        // vendor's status. Unparsed records and other certificate families
        // on the same vendor remain conservative vetoes.
        if fact.entity != target.entity {
            continue;
        }
        if fact.certificate != target.certificate {
            return Unresolved;
        }
        let index = if !fact.active {
            negative_index
        } else {
            1 - negative_index
        };
        if winner.is_some_and(|previous| previous != index) {
            return Unresolved;
        }
        winner = Some(index);
    }
    winner.map_or(Unresolved, Unique)
}

#[derive(PartialEq, Eq)]
struct DeviceOriginStatus {
    client: String,
    history_client: Option<String>,
    incompatible: bool,
}

/// Strict PT-BR access-origin relation used by the registered PIX failure
/// family. "Never seen and incompatible" supports the claim; a habitual,
/// previously registered device refutes it. Other clients and policy rules
/// are not evidence about the queried access.
fn device_origin_status(text: &str) -> Option<DeviceOriginStatus> {
    let facts = clause_facts(text);
    if facts.modality != "asserted"
        || facts.source.is_some()
        || facts.correction
        || facts.has_anaphor
    {
        return None;
    }
    let folded = fold_text(text.trim());
    let surface = folded.strip_suffix('.').unwrap_or(&folded);
    if surface.is_empty()
        || surface.len() > 4096
        || !surface
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | ','))
    {
        return None;
    }
    let habitual_comma = surface.ends_with(", ja registrado anteriormente");
    if surface.contains(',') && !habitual_comma {
        return None;
    }
    let normalized = if habitual_comma {
        surface.replace(',', "")
    } else {
        surface.to_string()
    };
    let words: Vec<_> = normalized.split_whitespace().collect();
    let valid_client = |word: &str| word.len() == 3 && word.bytes().all(|b| b.is_ascii_digit());
    let (client, history_client, incompatible) = match words.as_slice() {
        ["o", "acesso", "de", "cliente", id, "ocorreu", "de", "um", "dispositivo", "incompativel", "com", "o", "historico"]
            if valid_client(id) =>
        {
            (*id, None, true)
        }
        ["o", "acesso", "de", "cliente", id, "nao", "ocorreu", "de", "um", "dispositivo", "incompativel", "com", "o", "historico"]
            if valid_client(id) =>
        {
            (*id, None, false)
        }
        ["o", "acesso", "de", "cliente", id, "ocorreu", "de", "um", "dispositivo", "incompativel", "com", "o", "historico", "de", "cliente", history_id]
            if valid_client(id) && valid_client(history_id) =>
        {
            (*id, Some(*history_id), true)
        }
        ["o", "acesso", "foi", "realizado", "de", "um", "dispositivo", "nunca", "visto", "e", "incompativel", "com", "o", "historico", "de", "cliente", id]
            if valid_client(id) =>
        {
            (*id, Some(*id), true)
        }
        ["o", "acesso", "nao", "foi", "realizado", "de", "um", "dispositivo", "incompativel", "com", "o", "historico", "de", "cliente", id]
            if valid_client(id) =>
        {
            (*id, Some(*id), false)
        }
        ["o", "acesso", "foi", "realizado", "do", "dispositivo", "habitual", "de", "cliente", id, "ja", "registrado", "anteriormente"]
            if valid_client(id) && habitual_comma && facts.temporal == "past" =>
        {
            (*id, None, false)
        }
        _ => return None,
    };
    if !habitual_comma && facts.temporal != "unspecified" {
        return None;
    }
    Some(DeviceOriginStatus {
        client: client.to_string(),
        history_client: history_client.map(str::to_string),
        incompatible,
    })
}

pub(crate) fn atomic_device_origin_relation(evidence: &str, claim: &str) -> Option<(bool, bool)> {
    let evidence = device_origin_status(evidence)?;
    let claim = device_origin_status(claim)?;
    (evidence.client == claim.client
        && evidence
            .history_client
            .as_ref()
            .is_none_or(|id| id == &evidence.client))
    .then_some((
        evidence.incompatible == claim.incompatible,
        !evidence.incompatible,
    ))
}

/// Resolve only the explicit Portuguese beneficiary-history pair used by the
/// PIX evidence contract. A recipient who has never received funds from a
/// customer is not a recurring beneficiary of that same customer.
pub(crate) fn atomic_beneficiary_recurrence_relation(
    evidence: &str,
    claim: &str,
) -> Option<(bool, bool)> {
    fn client_id(word: &str) -> bool {
        word.len() == 3 && word.bytes().all(|byte| byte.is_ascii_digit())
    }
    fn tokens(text: &str, allow_past: bool) -> Option<Vec<String>> {
        let facts = clause_facts(text);
        if facts.modality != "asserted"
            || facts.source.is_some()
            || facts.correction
            || facts.has_anaphor
            || !(facts.temporal == "unspecified" || (allow_past && facts.temporal == "past"))
        {
            return None;
        }
        let folded = fold_text(text.trim());
        let surface = folded.strip_suffix('.').unwrap_or(&folded);
        if surface.is_empty()
            || surface.len() > 1024
            || !surface.chars().all(|ch| ch.is_alphanumeric() || ch == ' ')
        {
            return None;
        }
        Some(surface.split_whitespace().map(str::to_owned).collect())
    }
    let claim = tokens(claim, false)?;
    let evidence = tokens(evidence, true)?;
    if claim.len() != 9
        || claim[0] != "o"
        || claim[1] != "destinatario"
        || claim[2] != "e"
        || claim[3] != "um"
        || claim[4] != "beneficiario"
        || claim[5] != "recorrente"
        || claim[6] != "de"
        || claim[7] != "cliente"
    {
        return None;
    }
    let client = &claim[8];
    if !client_id(client) {
        return None;
    }
    let evidence_client = if evidence.len() == 11
        && evidence[0] == "o"
        && evidence[1] == "destinatario"
        && evidence[2] == "da"
        && evidence[3] == "transferencia"
        && evidence[4] == "nunca"
        && evidence[5] == "havia"
        && evidence[6] == "recebido"
        && evidence[7] == "valores"
        && evidence[8] == "de"
        && evidence[9] == "cliente"
    {
        &evidence[10]
    } else if evidence.len() == 9
        && evidence[0] == "o"
        && evidence[1] == "destinatario"
        && evidence[2] == "nunca"
        && evidence[3] == "havia"
        && evidence[4] == "recebido"
        && evidence[5] == "valores"
        && evidence[6] == "de"
        && evidence[7] == "cliente"
    {
        &evidence[8]
    } else if evidence.len() == 10
        && evidence[0] == "o"
        && evidence[1] == "destinatario"
        && evidence[2] == "da"
        && evidence[3] == "transferencia"
        && evidence[4] == "nunca"
        && evidence[5] == "recebeu"
        && evidence[6] == "valores"
        && evidence[7] == "de"
        && evidence[8] == "cliente"
    {
        &evidence[9]
    } else {
        return None;
    };
    (evidence_client == client).then_some((false, true))
}

/// Exact ledger count relation for duplicate settlement. Only an explicit
/// single-vs-two count tied to the same merchant reference can settle this
/// proposition; policy text, amount similarity, and other references cannot.
pub(crate) fn atomic_duplicate_settlement_relation(
    evidence: &str,
    claim: &str,
) -> Option<(bool, bool)> {
    fn tokens(text: &str) -> Option<Vec<String>> {
        let facts = clause_facts(text);
        if facts.modality != "asserted"
            || facts.temporal != "unspecified"
            || facts.source.is_some()
            || facts.correction
            || facts.has_anaphor
        {
            return None;
        }
        let folded = fold_text(text.trim());
        let surface = folded.strip_suffix('.').unwrap_or(&folded);
        if surface.is_empty()
            || surface.len() > 1024
            || !surface
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == ' ' || ch == '-')
        {
            return None;
        }
        Some(surface.split_whitespace().map(str::to_owned).collect())
    }
    let claim = tokens(claim)?;
    let evidence = tokens(evidence)?;
    if claim.len() != 8
        || claim[0] != "two"
        || claim[1] != "settled"
        || claim[2] != "authorizations"
        || claim[3] != "appear"
        || claim[4] != "for"
        || claim[5] != "merchant"
        || claim[6] != "reference"
    {
        return None;
    }
    let reference = &claim[7];
    let valid_reference = |value: &str| {
        value.strip_prefix("m-").is_some_and(|digits| {
            !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
        })
    };
    if !valid_reference(reference) {
        return None;
    }
    let (evidence_reference, count) = if evidence.len() == 12
        && evidence[0] == "a"
        && evidence[1] == "single"
        && evidence[2] == "settled"
        && evidence[3] == "authorization"
        && evidence[4] == "for"
        && evidence[5] == "usd"
        && !evidence[6].is_empty()
        && evidence[6].bytes().all(|byte| byte.is_ascii_digit())
        && evidence[7] == "appears"
        && evidence[8] == "under"
        && evidence[9] == "merchant"
        && evidence[10] == "reference"
    {
        (&evidence[11], 1)
    } else if evidence.len() == 11
        && evidence[0] == "two"
        && evidence[1] == "settled"
        && evidence[2] == "authorizations"
        && evidence[3] == "for"
        && evidence[4] == "usd"
        && !evidence[5].is_empty()
        && evidence[5].bytes().all(|byte| byte.is_ascii_digit())
        && evidence[6] == "appear"
        && evidence[7] == "under"
        && evidence[8] == "merchant"
        && evidence[9] == "reference"
    {
        (&evidence[10], 2)
    } else if evidence == claim {
        (&evidence[7], 2)
    } else {
        // An explicit exact count excludes other settlements; an unqualified
        // singular observation does not. Match the entire assertion, including
        // status and reference, rather than a substring or a policy antecedent.
        let words: Vec<_> = evidence.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["exactly", "one", "settled", "authorization", "appears", "under" | "for", "merchant", "reference", _] => {
                (&evidence[8], 1)
            }
            ["two", "settled", "authorizations", "were", "recorded", "under" | "for", "merchant", "reference", _] => {
                (&evidence[8], 2)
            }
            ["exactly", "two", "settled", "authorizations", "appear", "under" | "for", "merchant", "reference", _] => {
                (&evidence[8], 2)
            }
            _ => return None,
        }
    };
    (evidence_reference == reference).then_some((count == 2, count == 1))
}

/// Normalize only a complete positive/negative settlement proposition.
/// The polarity is separate from the reference and the factual assertion.
fn settlement_option_claim(text: &str) -> Option<(String, bool)> {
    let folded = fold_text(text.trim());
    let surface = folded.strip_suffix('.').unwrap_or(&folded);
    let (positive, polarity) = if let Some(reference) =
        surface.strip_prefix("two settled authorizations appear for merchant reference ")
    {
        (reference, true)
    } else {
        (
            surface
                .strip_prefix("two settled authorizations do not appear for merchant reference ")?,
            false,
        )
    };
    let digits = positive.strip_prefix("m-")?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some((
        format!("two settled authorizations appear for merchant reference {positive}"),
        polarity,
    ))
}

pub(crate) fn atomic_settlement_option_relation(record: &str, option: &str) -> Option<bool> {
    let (claim, polarity) = settlement_option_claim(option)?;
    let entails = if let Some((record_claim, record_polarity)) = settlement_option_claim(record) {
        if record_claim != claim {
            return None;
        }
        record_polarity
    } else {
        atomic_duplicate_settlement_relation(record, &claim)?.0
    };
    Some(entails == polarity)
}

pub(crate) fn atomic_settlement_options(
    records: &[&str],
    options: &[&str],
) -> crate::quantity::SymbolicOptionProof {
    use crate::quantity::SymbolicOptionProof::*;
    let [left, right] = options else {
        return NotApplicable;
    };
    let (Some((left_claim, left_polarity)), Some((right_claim, right_polarity))) = (
        settlement_option_claim(left),
        settlement_option_claim(right),
    ) else {
        return NotApplicable;
    };
    if left_claim != right_claim || left_polarity == right_polarity {
        return NotApplicable;
    }
    if !(1..=8).contains(&records.len()) {
        return Unresolved;
    }
    let mut winner = None;
    for record in records {
        let Some(entails_left) = atomic_settlement_option_relation(record, left) else {
            // A related but unparsed record may contradict an exact proof.
            let folded = fold_text(record);
            if folded.contains("authorization") && folded.contains("merchant reference") {
                return Unresolved;
            }
            continue;
        };
        let index = usize::from(!entails_left);
        if winner.is_some_and(|previous| previous != index) {
            return Unresolved;
        }
        winner = Some(index);
    }
    winner.map_or(Unresolved, Unique)
}

/// Resolve the explicit regional-addendum renewal status pair. This is a
/// single-document fact, not a cross-document consistency shortcut: only a
/// complete affirmative termination or confirmation frame is accepted.
pub(crate) fn atomic_renewal_termination_relation(
    evidence: &str,
    claim: &str,
) -> Option<(bool, bool)> {
    fn tokens(text: &str) -> Option<Vec<String>> {
        let facts = clause_facts(text);
        if facts.modality != "asserted"
            || facts.temporal != "unspecified"
            || facts.correction
            || facts.has_anaphor
        {
            return None;
        }
        let folded = fold_text(text.trim());
        let surface = folded.strip_suffix('.').unwrap_or(&folded);
        if surface.is_empty()
            || surface.len() > 1024
            || !surface
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == ' ')
        {
            return None;
        }
        Some(surface.split_whitespace().map(str::to_owned).collect())
    }
    let claim = tokens(claim)?;
    if claim.as_slice()
        != [
            "the",
            "regional",
            "addendum",
            "terminates",
            "automatic",
            "renewal",
        ]
    {
        return None;
    }
    let evidence = tokens(evidence)?;
    if evidence.as_slice()
        == [
            "the",
            "regional",
            "addendum",
            "terminates",
            "automatic",
            "renewal",
            "and",
            "requires",
            "a",
            "new",
            "signed",
            "order",
            "form",
        ]
    {
        return Some((true, false));
    }
    if evidence.len() == 13
        && evidence[..6]
            == [
                "the",
                "regional",
                "addendum",
                "confirms",
                "automatic",
                "renewal",
            ]
        && evidence[6] == "for"
        && (evidence[7].bytes().all(|byte| byte.is_ascii_digit())
            || matches!(
                evidence[7].as_str(),
                "one"
                    | "two"
                    | "three"
                    | "four"
                    | "five"
                    | "six"
                    | "seven"
                    | "eight"
                    | "nine"
                    | "ten"
                    | "eleven"
                    | "twelve"
            ))
        && evidence[8] == "months"
        && evidence[9] == "with"
        && evidence[10].bytes().all(|byte| byte.is_ascii_digit())
        && evidence[11] == "days"
        && evidence[12] == "notice"
    {
        return Some((false, true));
    }
    None
}

fn device_origin_scope_conflict(evidence: &str, claim: &str) -> bool {
    let (Some(evidence), Some(claim)) =
        (device_origin_status(evidence), device_origin_status(claim))
    else {
        return false;
    };
    evidence.client != claim.client
        || evidence
            .history_client
            .as_ref()
            .is_some_and(|id| id != &evidence.client)
}

fn device_origin_mentions_client(text: &str, client: &str) -> bool {
    let folded = fold_text(text);
    let words: Vec<_> = folded.split_whitespace().collect();
    words.windows(2).any(|pair| pair == ["cliente", client])
        && words.contains(&"acesso")
        && words.contains(&"dispositivo")
        && (words.contains(&"incompativel")
            || words.contains(&"habitual")
            || words.contains(&"nunca")
            || words.contains(&"registrado"))
}

pub(crate) fn atomic_device_origin_options(
    records: &[&str],
    options: &[&str],
) -> crate::quantity::SymbolicOptionProof {
    use crate::quantity::SymbolicOptionProof::*;
    let [left, right] = options else {
        return NotApplicable;
    };
    let Some((false, left_negated)) = atomic_device_origin_relation(left, right) else {
        return NotApplicable;
    };
    let Some((false, right_negated)) = atomic_device_origin_relation(right, left) else {
        return NotApplicable;
    };
    if left_negated == right_negated {
        return NotApplicable;
    }
    if !(1..=8).contains(&records.len()) {
        return Unresolved;
    }
    let (negative, negative_index) = if left_negated {
        (*left, 0)
    } else {
        (*right, 1)
    };
    let mut winner = None;
    let mut matched_records = 0usize;
    let Some(target_client) = device_origin_status(negative).map(|status| status.client) else {
        return Unresolved;
    };
    for record in records {
        let Some(status) = device_origin_status(record) else {
            if device_origin_mentions_client(record, &target_client) {
                return Unresolved;
            }
            continue;
        };
        // Explicit facts about another client are out of scope, not evidence
        // for or against this client's access. Do not let policy or unrelated
        // transaction records veto a unique device-origin proof.
        if status.client != target_client {
            continue;
        }
        if status
            .history_client
            .as_ref()
            .is_some_and(|id| id != &status.client)
        {
            return Unresolved;
        }
        let Some((entails_negative, _)) = atomic_device_origin_relation(record, negative) else {
            return Unresolved;
        };
        matched_records += 1;
        let index = if entails_negative {
            negative_index
        } else {
            1 - negative_index
        };
        if winner.is_some_and(|previous| previous != index) {
            return Unresolved;
        }
        winner = Some(index);
    }
    if matched_records == 0 {
        Unresolved
    } else {
        winner.map_or(Unresolved, Unique)
    }
}

fn action_forms() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    IRREGULAR_ACTION_FORMS
        .iter()
        .chain(REGULAR_ACTION_FORMS)
        .copied()
}

fn recipient_predicate(base: &str) -> bool {
    matches!(
        base,
        "send"
            | "give"
            | "lend"
            | "bring"
            | "sell"
            | "deliver"
            | "return"
            | "transfer"
            | "ship"
            | "transport"
    )
}

fn irregular_past_form(base: &str) -> Option<&'static str> {
    IRREGULAR_ACTION_FORMS
        .iter()
        .find_map(|&(b, past, _)| (b == base).then_some(past))
}

fn atomic_action_surface(text: &str) -> Option<Vec<&str>> {
    let text = text.trim();
    let text = text.strip_suffix('.').unwrap_or(text).trim_end();
    if text.len() > 4096 || !text.bytes().all(|b| b.is_ascii_alphabetic() || b == b' ') {
        return None;
    }
    let facts = clause_facts(text);
    if facts.modality != "asserted"
        || facts.temporal != "unspecified"
        || facts.source.is_some()
        || facts.correction
        || facts.has_anaphor
    {
        return None;
    }
    Some(text.split_whitespace().collect())
}
fn definite_action_phrase(words: &[&str], subject: bool) -> bool {
    (2..=3).contains(&words.len())
        && words[0] == if subject { "The" } else { "the" }
        && words[1..].iter().all(|word| {
            word.bytes().all(|b| b.is_ascii_lowercase())
                && !NEGATIONS.contains(word)
                && !DETERMINERS.contains(word)
                && !SCOPE_BOUNDARIES.contains(word)
                && !matches!(
                    *word,
                    "any"
                        | "all"
                        | "every"
                        | "some"
                        | "only"
                        | "also"
                        | "who"
                        | "whom"
                        | "whose"
                        | "which"
                        | "that"
                        | "if"
                        | "unless"
                        | "when"
                        | "where"
                        | "while"
                        | "before"
                        | "after"
                        | "during"
                        | "for"
                        | "to"
                        | "from"
                        | "with"
                        | "by"
                        | "of"
                        | "in"
                        | "on"
                        | "at"
                        | "as"
                        | "did"
                        | "does"
                        | "was"
                        | "were"
                        | "is"
                        | "are"
                        | "be"
                        | "have"
                        | "had"
                        | "has"
                )
        })
}

fn action_participant_name(word: &str) -> bool {
    let mut bytes = word.bytes();
    word.len() >= 2
        && bytes.next().is_some_and(|b| b.is_ascii_uppercase())
        && bytes.all(|b| b.is_ascii_lowercase())
}
#[derive(PartialEq, Eq)]
struct RecipientAction<'a> {
    actor: &'a [&'a str],
    object: &'a [&'a str],
    recipient: &'a [&'a str],
    predicate: &'static str,
}
fn recipient_action<'a>(words: &'a [&'a str], negated: bool) -> Option<RecipientAction<'a>> {
    let to = words.iter().position(|w| *w == "to")?;
    let participant = |phrase: &[&str], subject| {
        definite_action_phrase(phrase, subject)
            || matches!(phrase, [single] if action_participant_name(single))
    };
    fn identity<'a>(phrase: &'a [&'a str]) -> &'a [&'a str] {
        if matches!(phrase.first(), Some(&"The" | &"the")) {
            &phrase[1..]
        } else {
            phrase
        }
    }
    if let Some(by) = words.iter().position(|w| *w == "by") {
        if by <= to + 1 {
            return None;
        }
        let i = words[..to]
            .iter()
            .position(|w| matches!(*w, "was" | "were"))?;
        let object = &words[..i];
        let recipient = &words[to + 1..by];
        let actor = &words[by + 1..];
        let part = match (&words[i..to], negated) {
            (["was" | "were", "not", part], true) | (["was" | "were", part], false) => *part,
            _ => return None,
        };
        let predicate = action_forms().find_map(|(base, _, participle)| {
            (recipient_predicate(base) && participle == part).then_some(base)
        })?;
        if !participant(object, true)
            || !participant(recipient, false)
            || !participant(actor, false)
        {
            return None;
        }
        return Some(RecipientAction {
            actor: identity(actor),
            object: identity(object),
            recipient: identity(recipient),
            predicate,
        });
    }
    let recipient = &words[to + 1..];
    if !participant(recipient, false) {
        return None;
    }
    // Match the complete active frame. No inferred or omitted argument,
    // additional qualifier, or arbitrary verb stemming is permitted.
    for (base, past, _) in action_forms() {
        if !recipient_predicate(base) {
            continue;
        }
        let Some(i) = words[..to]
            .iter()
            .position(|w| *w == if negated { base } else { past })
        else {
            continue;
        };
        let start = if negated {
            let start = i.checked_sub(2)?;
            if words[start..i] != ["did", "not"] {
                continue;
            }
            start
        } else {
            i
        };
        let actor = &words[..start];
        let object = &words[i + 1..to];
        if participant(actor, true) && participant(object, false) {
            return Some(RecipientAction {
                actor: identity(actor),
                object: identity(object),
                recipient: identity(recipient),
                predicate: base,
            });
        }
    }
    None
}

/// Use the same validated three-argument frames for inference and role-swap
/// detection. This prevents the fallback from treating a passive permutation
/// as decisive evidence merely because all surface tokens are present.
pub(crate) fn exact_passive_recipient_role_swap(evidence: &str, claim: &str) -> Option<bool> {
    if !evidence.contains(" to ")
        || !claim.contains(" to ")
        || !(evidence.contains(" by ") || claim.contains(" by "))
    {
        return None;
    }
    let left_words = atomic_action_surface(evidence)?;
    let right_words = atomic_action_surface(claim)?;
    let left = recipient_action(&left_words, evidence.contains(" not "))?;
    let right = recipient_action(&right_words, claim.contains(" not "))?;
    if left.predicate != right.predicate || left == right {
        return Some(false);
    }
    let mut a = [left.actor, left.object, left.recipient];
    let mut b = [right.actor, right.object, right.recipient];
    a.sort_unstable();
    b.sort_unstable();
    Some(a == b)
}

/// Exact simple-past transitive relation in active or explicit-agent passive
/// voice. Returns (entailment, evidence negation) for identical action frames.
/// Do not infer missing objects, quantifier subsumption or temporal scope.
pub(crate) fn atomic_irregular_action_relation(
    evidence: &str,
    claim: &str,
) -> Option<(bool, bool)> {
    if let Some(relation) = portuguese_action_relation(evidence, claim) {
        return Some(relation);
    }
    #[derive(PartialEq, Eq)]
    struct Action<'a> {
        actor: &'a [&'a str],
        object: &'a [&'a str],
        predicate: &'static str,
    }
    fn action<'a>(words: &'a [&'a str], negated: bool) -> Option<Action<'a>> {
        fn participant<'a>(phrase: &'a [&'a str], subject: bool) -> Option<&'a [&'a str]> {
            if definite_action_phrase(phrase, subject) {
                Some(&phrase[1..])
            } else if matches!(phrase, [name] if action_participant_name(name)) {
                Some(phrase)
            } else {
                None
            }
        }
        if let Some(by) = words.iter().position(|w| *w == "by") {
            let actor = &words[by + 1..];
            let i = words[..by]
                .iter()
                .position(|w| matches!(*w, "was" | "were"))?;
            let object = &words[..i];
            let part = match (&words[i..by], negated) {
                (["was" | "were", "not", part], true) | (["was" | "were", part], false) => *part,
                _ => return None,
            };
            let predicate = action_forms()
                .find_map(|(base, _, participle)| (participle == part).then_some(base))?;
            return Some(Action {
                actor: participant(actor, false)?,
                object: participant(object, true)?,
                predicate,
            });
        }
        let i = words.iter().position(|w| *w == "the")?;
        let object = &words[i..];
        let (actor, predicate) = if negated {
            let start = i.checked_sub(3)?;
            let ["did", "not", base] = &words[start..i] else {
                return None;
            };
            let predicate = action_forms().find_map(|(b, _, _)| (b == *base).then_some(b))?;
            (&words[..start], predicate)
        } else {
            let start = i.checked_sub(1)?;
            let predicate = action_forms()
                .find_map(|(base, past, _)| (past == words[start]).then_some(base))?;
            (&words[..start], predicate)
        };
        Some(Action {
            actor: participant(actor, true)?,
            object: participant(object, false)?,
            predicate,
        })
    }
    // A short named payment frame has no article. Preserve both participant
    // identities and the direction of payment when resolving pay/paid.
    fn named_payment<'a>(words: &[&'a str]) -> Option<(&'a str, &'a str)> {
        let (actor, object) = match words {
            [actor, "paid", object] | [actor, "did", "not", "pay", object] => (*actor, *object),
            [object, "was", "paid", "by", actor] | [object, "was", "not", "paid", "by", actor] => {
                (*actor, *object)
            }
            _ => return None,
        };
        (action_participant_name(actor) && action_participant_name(object) && actor != object)
            .then_some((actor, object))
    }
    // Fast reject before allocating or classifying unrelated records.
    let left_negated = evidence.contains(" not ");
    let right_negated = claim.contains(" not ");
    if !left_negated && !right_negated && (evidence.contains(" by ") == claim.contains(" by ")) {
        return None;
    }
    let left = atomic_action_surface(evidence)?;
    let right = atomic_action_surface(claim)?;
    if let (Some(a), Some(b)) = (
        recipient_action(&left, left_negated),
        recipient_action(&right, right_negated),
    ) {
        return (a == b).then_some((left_negated == right_negated, left_negated));
    }
    if let (Some(a), Some(b)) = (named_payment(&left), named_payment(&right)) {
        return (a == b).then_some((left_negated == right_negated, left_negated));
    }
    let a = action(&left, left_negated)?;
    let b = action(&right, right_negated)?;
    (a == b).then_some((left_negated == right_negated, left_negated))
}

#[cfg(test)]
pub(crate) fn atomic_irregular_past_denial(evidence: &str, claim: &str) -> bool {
    evidence.contains(" not ")
        && atomic_irregular_action_relation(evidence, claim) == Some((false, true))
}

/// Share the already validated action-frame relation with binary Choice and
/// Score. Applicability requires two explicit logical complements, not merely
/// alternatives with similar vocabulary. Every active record must prove the
/// same alternative; foreign participants, modality and conflict fail closed.
pub(crate) fn atomic_action_options(
    records: &[&str],
    options: &[&str],
) -> crate::quantity::SymbolicOptionProof {
    use crate::quantity::SymbolicOptionProof::*;
    let [left, right] = options else {
        return NotApplicable;
    };
    let Some((false, left_negated)) = atomic_irregular_action_relation(left, right) else {
        return NotApplicable;
    };
    let Some((false, right_negated)) = atomic_irregular_action_relation(right, left) else {
        return NotApplicable;
    };
    if left_negated == right_negated {
        return NotApplicable;
    }
    if !(1..=8).contains(&records.len()) {
        return Unresolved;
    }
    // Comparing against the negative anchor also handles positive/positive
    // identity, which the underlying relation deliberately fast-rejects.
    let (negative, negative_index) = if left_negated {
        (*left, 0)
    } else {
        (*right, 1)
    };
    let mut winner = None;
    for record in records {
        let Some((entails_negative, _)) = atomic_irregular_action_relation(record, negative) else {
            return Unresolved;
        };
        let index = if entails_negative {
            negative_index
        } else {
            1 - negative_index
        };
        if winner.is_some_and(|prior| prior != index) {
            return Unresolved;
        }
        winner = Some(index);
    }
    winner.map_or(Unresolved, Unique)
}

/// A denial over every member of an explicitly named class refutes a
/// positive assertion about a definite member of that *same* surface class.
/// This deliberately does not assume that a compound noun, modified noun,
/// synonym, singular/plural conversion or omitted referent denotes a subset.
pub(crate) fn atomic_quantified_object_denial(evidence: &str, claim: &str) -> bool {
    fn surface(text: &str) -> Option<Vec<&str>> {
        let text = text.trim();
        let text = text.strip_suffix('.').unwrap_or(text).trim_end();
        if text.len() > 4096 || !text.chars().all(|c| c.is_alphabetic() || c == ' ') {
            return None;
        }
        let facts = clause_facts(text);
        if facts.modality != "asserted"
            || facts.temporal != "unspecified"
            || facts.source.is_some()
            || facts.correction
            || facts.has_anaphor
        {
            return None;
        }
        Some(text.split_whitespace().collect())
    }
    fn content(word: &str) -> bool {
        let folded = canonical(word);
        word.chars().count() >= 3
            && word.chars().all(char::is_lowercase)
            && !PROP_STOPWORDS.contains(&folded.as_str())
            && !NEGATIONS.contains(&folded.as_str())
            && !DETERMINERS.contains(&folded.as_str())
            && !SCOPE_BOUNDARIES.contains(&folded.as_str())
            && !matches!(
                folded.as_str(),
                "any"
                    | "all"
                    | "every"
                    | "each"
                    | "only"
                    | "more"
                    | "less"
                    | "other"
                    | "same"
                    | "who"
                    | "which"
                    | "when"
                    | "where"
                    | "while"
                    | "unless"
                    | "before"
                    | "after"
                    | "anything"
                    | "anyone"
                    | "everyone"
                    | "todos"
                    | "todas"
                    | "cada"
                    | "qualquer"
                    | "outro"
                    | "outra"
                    | "mais"
                    | "menos"
                    | "apenas"
                    | "somente"
                    | "antes"
                    | "depois"
                    | "quando"
                    | "onde"
            )
    }
    if !(evidence.contains(" did not ") && evidence.contains(" any ")
        || evidence.contains(" não ")
            && (evidence.contains(" nenhum ") || evidence.contains(" nenhuma ")))
    {
        return false;
    }
    let (Some(left), Some(right)) = (surface(evidence), surface(claim)) else {
        return false;
    };
    match (left.as_slice(), right.as_slice()) {
        (["The", actor, "did", "not", base, "any", class], ["The", other, past, "the", object]) => {
            actor == other
                && class == object
                && content(actor)
                && content(class)
                && base.bytes().all(|b| b.is_ascii_lowercase())
                && (irregular_past_form(base) == Some(*past)
                    || (base.len() >= 4
                        && past.strip_prefix(base).is_some_and(|suffix| {
                            suffix == "ed" && !base.ends_with('e')
                                || suffix == "d" && base.ends_with('e')
                        })))
        }
        (
            [article @ ("A" | "O"), actor, "não", verb, quantifier @ ("nenhum" | "nenhuma"), class],
            [other_article, other, past, definite, object],
        ) => {
            article == other_article
                && actor == other
                && verb == past
                && class == object
                && content(actor)
                && content(class)
                && content(verb)
                && (verb.ends_with("ou") || verb.ends_with("eu") || verb.ends_with("iu"))
                && matches!((*quantifier, *definite), ("nenhum", "o") | ("nenhuma", "a"))
        }
        _ => false,
    }
}

/// A negative existential over a named event class refutes a narrower
/// positive event of that class. This grammar does not generalize arbitrary
/// compound nouns, synonyms, tense changes or restricted negative scopes.
pub(crate) fn atomic_event_class_denial(evidence: &str, claim: &str) -> bool {
    const ACTIONS: &[(&str, &str)] = &[
        ("authorize", "authorized"),
        ("approve", "approved"),
        ("request", "requested"),
        ("order", "ordered"),
        ("perform", "performed"),
        ("schedule", "scheduled"),
    ];
    const EVENTS: &[&str] = &[
        "inspection",
        "repair",
        "replacement",
        "digitization",
        "installation",
        "removal",
        "shipment",
        "delivery",
        "cancellation",
        "approval",
        "audit",
        "translation",
        "publication",
        "registration",
        "renewal",
    ];
    fn surface(text: &str) -> Option<&str> {
        let text = atomic_conflict_surface(text);
        if text.is_empty()
            || text.len() > 1024
            || !text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' ')
        {
            return None;
        }
        let facts = clause_facts(text);
        (facts.modality == "asserted"
            && facts.temporal == "unspecified"
            && !facts.correction
            && !facts.has_anaphor)
            .then_some(text)
    }
    fn actor(words: &[&str]) -> bool {
        definite_action_phrase(words, true)
            || matches!(words, [name] if action_participant_name(name) && *name != "The")
            || matches!(words, [name, id] if action_participant_name(name) && *name != "The"
                && !id.is_empty() && id.len() <= 12 && id.bytes().all(|b| b.is_ascii_digit()))
    }
    // A preceding action is admissible only in a complete affirmative frame
    // with the same actor. In particular, do not inherit an actor from a
    // reported, relative, conditional or unfinished clause.
    fn preceding_action(words: &[&str], event: &str, action: &str) -> bool {
        // A different physical action can itself instantiate a performed
        // event (e.g. inspecting a panel performs an inspection). Do not
        // resolve that possible conflict through the coordination shortcut.
        if action == "performed" || words.iter().any(|w| *w == event || *w == action) {
            return false;
        }
        if let Some((verb, object)) = words.split_first() {
            if matches!(
                *verb,
                "checked"
                    | "inspected"
                    | "reviewed"
                    | "examined"
                    | "opened"
                    | "closed"
                    | "cleaned"
                    | "measured"
                    | "read"
                    | "sorted"
            ) && definite_action_phrase(object, false)
            {
                return true;
            }
        }
        // An explicit request for a different passive event is not an
        // assertion of the requested event. Only a closed vocabulary is
        // admitted; unknown or potentially equivalent event heads abstain.
        if let Some(rest) = words.strip_prefix(&["asked", "for"]) {
            if let Some((participle, rest)) = rest.split_last() {
                if let Some(object) = rest.strip_suffix(&["to", "be"]) {
                    let nominal = match *participle {
                        "printed" => "printing",
                        "explained" => "explanation",
                        "translated" => "translation",
                        "digitized" => "digitization",
                        "repaired" => "repair",
                        "inspected" => "inspection",
                        "installed" => "installation",
                        "replaced" => "replacement",
                        "removed" => "removal",
                        "published" => "publication",
                        "cancelled" | "canceled" => "cancellation",
                        _ => return false,
                    };
                    return nominal != event && definite_action_phrase(object, false);
                }
            }
        }
        false
    }
    if !evidence.contains(" did not ") {
        return false;
    }
    let (Some(evidence), Some(claim)) = (surface(evidence), surface(claim)) else {
        return false;
    };
    if clause_facts(claim).source.is_some() {
        return false;
    }
    let right: Vec<_> = claim.split_whitespace().collect();
    let Some((verb_pos, (base, past))) = right.iter().enumerate().find_map(|(i, word)| {
        ACTIONS
            .iter()
            .find(|(_, past)| word == past)
            .map(|action| (i, *action))
    }) else {
        return false;
    };
    let subject = &right[..verb_pos];
    if !actor(subject) {
        return false;
    }
    let mut object = &right[verb_pos + 1..];
    if object
        .first()
        .is_some_and(|w| matches!(*w, "a" | "an" | "the"))
    {
        object = &object[1..];
    }
    let [event, "of", complement @ ..] = object else {
        return false;
    };
    if !EVENTS.contains(event) || !definite_action_phrase(complement, false) {
        return false;
    }
    let left: Vec<_> = evidence.split_whitespace().collect();
    let Some(rest) = left.strip_prefix(subject) else {
        return false;
    };
    let denial = if let Some(split) = rest.iter().position(|w| *w == "but") {
        if !preceding_action(&rest[..split], event, past) {
            return false;
        }
        &rest[split + 1..]
    } else {
        rest
    };
    matches!(denial, ["did", "not", verb, "a" | "an" | "any", class] if *verb == base && class == event)
}

/// Keep grammatical negation separate from the relation to the proposition.
pub(crate) struct AtomicConflictEvidence<'a> {
    pub(crate) text: &'a str,
    pub(crate) supports: bool,
    pub(crate) negated: bool,
}

fn atomic_conflict_surface(text: &str) -> &str {
    let text = text.trim();
    text.strip_suffix('.').unwrap_or(text).trim_end()
}

fn has_atomic_negation(text: &str) -> bool {
    text.contains(" not ") || text.contains(" não ")
}

fn collect_atomic_conflict<'a>(
    sentences: impl Iterator<Item = &'a str>,
    claim: &str,
) -> Option<Vec<AtomicConflictEvidence<'a>>> {
    let claim = atomic_conflict_surface(claim);
    let mut evidence = Vec::new();
    let (mut has_support, mut has_opposition) = (false, false);
    for sentence in sentences {
        if evidence.len() == 32 || sentence.is_empty() || sentence.contains('.') {
            return None;
        }
        // Identity alone cannot establish a conflict: the opposing record
        // must pass a complete atomic proof for this same proposition.
        let (supports, negated) = if sentence == claim {
            (true, has_atomic_negation(sentence))
        } else if let Some(relation) = atomic_certificate_status_relation(sentence, claim) {
            relation
        } else if let Some(relation) = atomic_device_origin_relation(sentence, claim) {
            relation
        } else if let Some(relation) = atomic_beneficiary_recurrence_relation(sentence, claim) {
            relation
        } else if let Some(relation) = atomic_duplicate_settlement_relation(sentence, claim) {
            relation
        } else if let Some(relation) = atomic_renewal_termination_relation(sentence, claim) {
            relation
        } else if let Some(relation) = atomic_irregular_action_relation(sentence, claim) {
            relation
        } else if atomic_quantified_object_denial(sentence, claim)
            || atomic_event_class_denial(sentence, claim)
        {
            (false, true)
        } else {
            return None;
        };
        has_support |= supports;
        has_opposition |= !supports;
        evidence.push(AtomicConflictEvidence {
            text: sentence,
            supports,
            negated,
        });
    }
    (has_support && has_opposition).then_some(evidence)
}

/// A bounded record made entirely of proven atomic relations forms a
/// polarity conflict when support and opposition both occur. Repeated
/// assertions must not hide a conflict. Reject the entire shortcut if any
/// sentence is outside this grammar; do not erase discourse qualifiers.
/// Return the original sentence slices and their relations in source order.
pub(crate) fn atomic_denial_conflict<'a>(
    state: &'a str,
    claim: &str,
) -> Option<Vec<AtomicConflictEvidence<'a>>> {
    let state = state.trim();
    if state.len() > 8192 {
        return None;
    }
    let body = state.strip_suffix('.')?;
    if !body.contains(". ") {
        return None;
    }
    collect_atomic_conflict(body.split(". ").map(str::trim), claim)
}

/// Prove a polarity conflict across independently scoped atomic records.
/// Never concatenate records or remove contextual material to obtain a proof.
/// The caller must already have established record eligibility and scope.
pub(crate) fn atomic_denial_records_conflict<'a>(
    records: &[&'a str],
    claim: &str,
) -> Option<Vec<AtomicConflictEvidence<'a>>> {
    if !(2..=32).contains(&records.len())
        || records.iter().map(|record| record.len()).sum::<usize>() > 8192
    {
        return None;
    }
    collect_atomic_conflict(
        records.iter().map(|record| atomic_conflict_surface(record)),
        claim,
    )
}

/// A replacement must describe one complete, identified, factual property,
/// not merely share vocabulary or contain a matching fragment.
pub(crate) fn verified_replacement_scope_matches(previous: &str, successor: &str) -> bool {
    fn scope(text: &str) -> Option<(Vec<String>, usize)> {
        let text = text.trim().trim_end_matches('.').trim();
        if !text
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
        {
            return None;
        }
        let frame = binary_clause(&facts.tokens)?;
        if frame.subject.len() < 2
            || !frame
                .subject
                .last()
                .is_some_and(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
        {
            return None;
        }
        Some((frame.subject.to_vec(), frame.axis))
    }
    scope(previous).is_some_and(|old| scope(successor) == Some(old))
}

fn binary_relation(
    claim: &BinaryClause<'_>,
    facts: &ClauseFacts,
    proposition: &[String],
) -> Option<EvidenceItem> {
    if facts.modality != "asserted" || facts.temporal != "unspecified" || facts.source.is_some() {
        return None;
    }
    let evidence = binary_clause(&facts.tokens)?;
    let mut item = EvidenceItem::new("", "neutral");
    if evidence.subject != claim.subject || evidence.axis != claim.axis {
        // Both sides are complete frames. Neither another subject nor
        // another property can establish this claim by lexical overlap.
        return Some(item);
    }
    // Proposition negation is restored once by analyze_for_purpose. The
    // relation here is against its unsigned predicate.
    let agrees = (evidence.positive ^ evidence.negated) == claim.positive;
    item.role = if agrees { "supports" } else { "contradicts" }.to_string();
    item.coverage = 1.0;
    item.matched = proposition.to_vec();
    item.negations = usize::from(evidence.negated);
    if evidence.positive != claim.positive {
        item.antonym = Some(evidence.predicate.to_string());
    }
    Some(item)
}

/// Surface-form match: exact, or a conservative suffix inflection ("succeed" /
/// "succeeded", "arrive" / "arrived") with a bounded length difference. This is
/// deliberately not a stemmer: unrelated words that share a prefix of four
/// characters and differ by more than three characters do not match.
fn token_matches(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    let (short, long) = if left.len() <= right.len() {
        (left, right)
    } else {
        (right, left)
    };
    short.len() >= 4 && long.starts_with(short) && long.len() - short.len() <= 3
}

/// Factual attribution must not equate arbitrary prefix extensions such as
/// port/portal or carta/cartaz. Keep only bounded common inflection endings.
/// This is not a complete morphological or entity-identity analysis.
fn factual_token_matches(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    // Preserve the existing Portuguese copula equivalence for unmarked
    // temporal questions. Explicit temporal windows are checked separately.
    if matches!((left, right), ("esta", "estava") | ("estava", "esta")) {
        return true;
    }
    let (short, long) = if left.len() <= right.len() {
        (left, right)
    } else {
        (right, left)
    };
    if short.len() < 4 || !short.chars().all(char::is_alphabetic) {
        return false;
    }
    match long.strip_prefix(short) {
        Some("s" | "es" | "ed" | "ing") => true,
        Some("d") => short.ends_with('e'),
        _ => false,
    }
}

/// Position of the negation cue that scopes the token at `position`, if any.
/// The cue is returned, not a boolean, so the same cue scoping several
/// proposition tokens is still one negation ("no duplicate charge").
/// "Not only X" and "não apenas X" assert X rather than negate it.
/// A second independent negation, if present, remains a polarity cue.
pub(crate) fn is_additive_focus_cue(tokens: &[String], index: usize) -> bool {
    matches!(
        (
            tokens.get(index).map(String::as_str),
            tokens.get(index + 1).map(String::as_str)
        ),
        (Some("not"), Some("only")) | (Some("nao"), Some("apenas" | "somente" | "so"))
    )
}

/// Shared inventory of emphatic negative cues. Temporal and failure
/// expressions are excluded because they can carry separate event qualifiers.
pub(crate) fn emphatic_negation_spans(tokens: &[String]) -> Vec<std::ops::Range<usize>> {
    const PHRASES: &[&[&str]] = &[
        &["by", "no", "means"],
        &["in", "no", "way"],
        &["not", "at", "all"],
        &["de", "forma", "alguma"],
        &["de", "modo", "algum"],
        &["de", "jeito", "nenhum"],
        &["de", "maneira", "nenhuma"],
    ];
    let mut spans = Vec::new();
    let mut start = 0;
    while start < tokens.len() {
        if let Some(phrase) = PHRASES.iter().find(|phrase| {
            // "Not at all locations" is a quantifier, not emphatic negation.
            // Only normalize this ambiguous construction before a recognized
            // state predicate or a regular English past participle.
            let emphatic_all = *phrase != &["not", "at", "all"]
                || tokens.get(start + phrase.len()).is_some_and(|next| {
                    next.len() >= 4 && next.ends_with("ed")
                        || BINARY_STATES
                            .iter()
                            .chain(ANTONYMS)
                            .any(|(a, b)| next == a || next == b)
                });
            emphatic_all
                && tokens
                    .get(start..start + phrase.len())
                    .is_some_and(|window| {
                        window.iter().map(String::as_str).eq(phrase.iter().copied())
                    })
        }) {
            let end = start + phrase.len();
            spans.push(start..end);
            start = end;
        } else {
            start += 1;
        }
    }
    spans
}

fn contextual_negation(tokens: &[String], index: usize, portuguese: bool) -> bool {
    is_negation(&tokens[index])
        && !(portuguese && tokens[index] == "no")
        && !is_additive_focus_cue(tokens, index)
}

fn negation_position(
    tokens: &[String],
    position: usize,
    portuguese: bool,
    emphatic: &[std::ops::Range<usize>],
) -> Option<usize> {
    for back in 1..=3 {
        if position < back {
            break;
        }
        let index = position - back;
        let token = &tokens[index];
        if let Some(span) = emphatic.iter().find(|span| span.contains(&index)) {
            // Anchor the cue at the beginning of its span, even when its end
            // is the part nearest the predicate. Never count internal tokens.
            if span.end <= position {
                return Some(span.start);
            }
            continue;
        }
        if contextual_negation(tokens, index, portuguese) {
            return Some(index);
        }
        if SCOPE_BOUNDARIES.contains(&token.as_str()) {
            break;
        }
    }
    None
}

struct ClauseFacts {
    tokens: Vec<String>,
    portuguese: bool,
    source: Option<String>,
    temporal: &'static str,
    modality: &'static str,
    correction: bool,
    has_anaphor: bool,
}

/// Conservative lexical modality, separate from deontic requirements. Whole
/// tokens avoid interpreting names such as Mayfield as uncertainty. Bare May
/// in a calendar date is not a modal auxiliary.
fn has_epistemic_modality(tokens: &[String]) -> bool {
    tokens.iter().enumerate().any(|(i, token)| {
        let t = token.as_str();
        if matches!(
            t,
            "might"
                | "could"
                | "would"
                | "maybe"
                | "perhaps"
                | "possibly"
                | "probably"
                | "allegedly"
                | "apparently"
                | "supposedly"
                | "purportedly"
                | "presumably"
                | "talvez"
                | "possivelmente"
                | "provavelmente"
                | "aparentemente"
                | "supostamente"
                | "poderia"
                | "poderiam"
                | "presumivelmente"
        ) {
            return true;
        }
        if t == "may" {
            let date_neighbor = [
                i.checked_sub(1).and_then(|j| tokens.get(j)),
                tokens.get(i + 1),
            ]
            .into_iter()
            .flatten()
            .any(|s| s.bytes().all(|b| b.is_ascii_digit()));
            return !date_neighbor;
        }
        false
    }) || tokens.windows(2).any(|w| {
        matches!(
            (w[0].as_str(), w[1].as_str()),
            ("not", "confirmed" | "verified" | "necessarily")
                | (
                    "nao",
                    "confirmado" | "confirmada" | "verificado" | "verificada"
                )
                | ("pode" | "podem", "ser" | "estar" | "nao")
                | ("sem", "confirmacao")
                | ("nao", "necessariamente")
        )
    }) || tokens.windows(3).any(|w| {
        matches!(
            (w[0].as_str(), w[1].as_str(), w[2].as_str()),
            ("not", "been", "confirmed" | "verified")
                | ("not", "impossible", "that" | "for" | "to")
                | ("nao", "e", "impossivel")
                | ("nao", "foi" | "foram" | "esta" | "estao", "necessariamente")
                | ("cannot" | "cant", "rule", "out")
                | ("not", "ruled", "out")
                | (
                    "nao",
                    "foi" | "foram" | "esta" | "estao",
                    "confirmado"
                        | "confirmada"
                        | "confirmados"
                        | "confirmadas"
                        | "verificado"
                        | "verificada"
                        | "verificados"
                        | "verificadas"
                )
        )
    }) || tokens.windows(4).any(|w| {
        matches!(
            (w[0].as_str(), w[1].as_str(), w[2].as_str(), w[3].as_str()),
            ("cannot" | "cant", "be", "ruled", "out")
                | ("nao", "se", "pode", "descartar")
                | ("nao", "pode", "ser", "descartado" | "descartada")
        )
    })
}

/// Shared observation guard for structural reasoning and citation attribution.
/// Explicit uncertainty labels are recognized at the start of a clause, not
/// merely because an entity has a name such as "draft invoice".
pub(crate) fn has_epistemic_uncertainty(clause: &str) -> bool {
    let tokens = tokens_of(clause);
    has_epistemic_modality(&tokens)
        || tokens.first().is_some_and(|token| {
            matches!(
                token.as_str(),
                "unconfirmed" | "unverified" | "rumor" | "rumour" | "boato" | "rumores"
            )
        })
}

/// Explicit future state projections cannot establish an observed state. Use
/// bounded grammatical cues plus a future date marker, not bare topic words.
/// A claim about a schedule itself requires separate typed schedule evidence.
pub(crate) fn has_explicit_future_projection(clause: &str) -> bool {
    let tokens = tokens_of(clause);
    let future_date = tokens
        .iter()
        .any(|t| matches!(t.as_str(), "tomorrow" | "amanha"))
        || tokens.windows(2).any(|w| {
            matches!(
                (w[0].as_str(), w[1].as_str()),
                ("next", "week" | "month" | "year")
                    | ("proxima", "semana")
                    | ("proximo", "mes" | "ano")
            )
        });
    future_date
        && (tokens
            .windows(2)
            .any(|w| matches!((w[0].as_str(), w[1].as_str()), ("will" | "wont", "be")))
            || tokens
                .windows(3)
                .any(|w| w[0] == "will" && w[1] == "not" && w[2] == "be")
            || tokens
                .iter()
                .any(|t| matches!(t.as_str(), "estara" | "estarao" | "sera" | "serao")))
}

fn clause_facts(clause: &str) -> ClauseFacts {
    let tokens = tokens_of(clause);
    let lowered = canonical(clause);
    let quoted = clause.contains('"') || clause.contains('«') || clause.contains('\u{201c}');
    let source = detect_source(&lowered, &tokens);
    let reported_question = has_reported_question(&lowered);
    let conditional = CONDITIONAL_PREFIXES
        .iter()
        .any(|prefix| lowered.trim_start().starts_with(prefix));
    let modality = if clause.trim_end().ends_with('?') || reported_question {
        "interrogative"
    } else if conditional {
        "conditional"
    } else if has_explicit_future_projection(clause)
        || has_epistemic_uncertainty(clause)
        || has_ambiguous_binary_negation(clause)
        || has_binary_disjunction(clause)
    {
        "hypothetical"
    } else if has_normative_condition(clause) {
        "normative_rule"
    } else if quoted {
        "quoted"
    } else {
        "asserted"
    };
    let temporal = if tokens
        .iter()
        .any(|t| TEMPORAL_CURRENT.contains(&t.as_str()))
    {
        "current"
    } else if tokens.iter().any(|t| TEMPORAL_PAST.contains(&t.as_str())) {
        "past"
    } else if tokens.iter().any(|t| TEMPORAL_FUTURE.contains(&t.as_str())) {
        "future"
    } else {
        "unspecified"
    };
    ClauseFacts {
        portuguese: crate::noul_v93::is_portuguese_clause(&tokens, clause),
        source,
        temporal,
        modality,
        correction: CORRECTION_MARKERS
            .iter()
            .any(|marker| lowered.contains(marker)),
        has_anaphor: tokens.iter().any(|t| ANAPHORS.contains(&t.as_str())),
        tokens,
    }
}

fn detect_source(canonical_clause: &str, tokens: &[String]) -> Option<String> {
    let lowered = format!(" {} ", canonical_clause);
    // Explicit "according to X" wins over verb order.
    for cue in ["according to ", "segundo ", "de acordo com "] {
        if let Some(rest) = lowered.split(cue).nth(1) {
            let candidate: Vec<String> = rest
                .split(|c: char| !c.is_alphanumeric())
                .filter(|token| !token.is_empty() && !DETERMINERS.contains(token))
                .take(2)
                .map(str::to_string)
                .collect();
            if !candidate.is_empty() {
                return Some(candidate.join(" "));
            }
        }
    }
    let reported_question = has_reported_question(&lowered);
    let verb_position = tokens.iter().position(|token| {
        REPORTING_VERBS.contains(&token.as_str())
            || (reported_question && is_question_reporting_verb(token))
    })?;
    if verb_position == 0 {
        return None;
    }
    let source: Vec<String> = tokens[..verb_position]
        .iter()
        .filter(|token| !DETERMINERS.contains(&token.as_str()))
        .cloned()
        .collect();
    if source.is_empty() {
        None
    } else {
        Some(source.join(" "))
    }
}

/// Split a state into clause-like units: sentence terminators, semicolons and
/// explicit contrast connectors. Order is preserved because correction and
/// temporal resolution depend on it.
fn split_clauses(text: &str) -> Vec<(String, Option<String>)> {
    let mut sentences: Vec<String> = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (index, ch) in chars.iter().enumerate() {
        // A period only ends a sentence when it is followed by a space or the end
        // of the text and does not sit between digits. Otherwise "TLS 1.3 is
        // enabled" splits into "TLS 1" and "3 is enabled", and neither half can
        // address the proposition — which is how a version number used to erase the
        // cross-evidence conflict it should have produced.
        let ends_sentence = match ch {
            '.' => {
                let next_is_blank = chars.get(index + 1).is_none_or(|c| c.is_whitespace());
                let between_digits = index > 0
                    && chars[index - 1].is_ascii_digit()
                    && chars.get(index + 1).is_some_and(|c| c.is_ascii_digit());
                next_is_blank && !between_digits
            }
            '!' | '?' | ';' | '\n' => true,
            _ => false,
        };
        if ends_sentence {
            if !current.trim().is_empty() {
                if *ch == '?' {
                    current.push('?');
                }
                sentences.push(current.trim().to_string());
            }
            current.clear();
        } else {
            current.push(*ch);
        }
    }
    if !current.trim().is_empty() {
        sentences.push(current.trim().to_string());
    }

    let mut out = Vec::new();
    for sentence in sentences {
        if let Some((left, right)) = binary_assertion_then_question(&sentence) {
            out.push((left.to_string(), None));
            out.push((right.to_string(), None));
            continue;
        }
        // Keep the whole question non-assertive, including coordinated parts.
        if sentence.ends_with('?') || has_reported_question(&canonical(&sentence)) {
            out.push((sentence, None));
            continue;
        }
        if has_ambiguous_binary_negation(&sentence) || has_binary_disjunction(&sentence) {
            out.push((sentence, None));
            continue;
        }
        if let Some((left, right)) = coordinated_binary_states(&sentence) {
            out.push((left.to_string(), None));
            out.push((right.to_string(), None));
            continue;
        }
        if let Some((left, right, prefix)) = coordinated_shared_binary_states(&sentence) {
            out.push((left.to_string(), None));
            out.push((right.to_string(), Some(prefix)));
            continue;
        }
        let mut start = 0usize;
        let mut antecedent: Option<String> = None;
        for (byte, word) in word_spans(&sentence) {
            let folded = canonical(&sentence[byte..byte + word]);
            if CONTRAST_CONNECTORS.contains(&folded.as_str()) && byte > start {
                let head = sentence[start..byte].trim();
                if !head.is_empty() {
                    let subject = antecedent
                        .as_deref()
                        .and_then(|left| inherited_subject(left, head));
                    out.push((head.to_string(), subject));
                    antecedent = Some(head.to_string());
                }
                start = byte;
            }
        }
        let tail = sentence[start..].trim();
        if !tail.is_empty() {
            let subject = antecedent
                .as_deref()
                .and_then(|left| inherited_subject(left, tail));
            out.push((tail.to_string(), subject));
        }
    }
    out
}

/// `(byte offset, byte length)` for each word, aligned so `text[offset..offset+len]`
/// is the exact original slice.
fn word_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = None;
    for (index, ch) in text.char_indices() {
        if ch.is_alphanumeric() {
            if start.is_none() {
                start = Some(index);
            }
        } else if let Some(begin) = start.take() {
            spans.push((begin, index - begin));
        }
    }
    if let Some(begin) = start {
        spans.push((begin, text.len() - begin));
    }
    spans
}

fn state_copula(token: &str) -> bool {
    matches!(
        token,
        "is" | "was"
            | "are"
            | "were"
            | "remains"
            | "remain"
            | "esta"
            | "estava"
            | "estao"
            | "estavam"
            | "foi"
            | "foram"
            | "permanece"
            | "permanecem"
    )
}

/// A bare state pronoun is not itself an entity identifier. Demonstratives
/// used as determiners ("this card") are deliberately not included.
pub(crate) fn starts_state_pronoun(text: &str) -> bool {
    let tokens = tokens_of(text);
    tokens
        .first()
        .is_some_and(|t| ANAPHORS.contains(&t.as_str()))
        && (tokens.get(1).is_some_and(|t| state_copula(t))
            || (tokens.get(1).is_some_and(|t| t == "nao")
                && tokens.get(2).is_some_and(|t| state_copula(t))))
}

/// Only a short, explicit, single-subject state assertion is eligible to bind
/// a pronoun. Reject embedded clauses, additional objects and qualifiers we
/// cannot interpret; keep the subject's original surface form.
fn explicit_state_subject(text: &str) -> Option<String> {
    if text.contains(['"', '\u{201c}', '\u{201d}', '?', ':', ';', ',']) {
        return None;
    }
    let facts = clause_facts(text);
    if facts.modality != "asserted" || facts.source.is_some() || facts.correction {
        return None;
    }
    let tokens = &facts.tokens;
    if !matches!(tokens.first()?.as_str(), "the" | "o" | "a" | "os" | "as") {
        return None;
    }
    let verb = tokens.iter().position(|t| state_copula(t))?;
    // This resolver supports singular it/ele/ela only. A plural state is not
    // an eligible antecedent even if its predicate happens to match.
    if !matches!(
        tokens[verb].as_str(),
        "is" | "was" | "remains" | "esta" | "estava" | "foi" | "permanece"
    ) {
        return None;
    }
    let end = verb - usize::from(verb > 0 && tokens[verb - 1] == "nao");
    if !(2..=5).contains(&end)
        || tokens[1..end].iter().any(|t| {
            PROP_STOPWORDS.contains(&t.as_str()) || ANAPHORS.contains(&t.as_str()) || is_negation(t)
        })
    {
        return None;
    }
    let tail = &tokens[verb + 1..];
    let tail = if tail.first().is_some_and(|t| t == "not" || t == "nao") {
        &tail[1..]
    } else {
        tail
    };
    let predicate = tail.first()?.as_str();
    let known_state = BINARY_STATES
        .iter()
        .chain(ANTONYMS)
        .any(|(a, b)| predicate == *a || predicate == *b)
        || matches!(
            predicate,
            "blocked" | "unblocked" | "bloqueado" | "bloqueada" | "desbloqueado" | "desbloqueada"
        );
    if !known_state
        || tail.len() > 2
        || (tail.len() == 2
            && !matches!(
                tail[1].as_str(),
                "yesterday"
                    | "today"
                    | "now"
                    | "previously"
                    | "currently"
                    | "ontem"
                    | "hoje"
                    | "agora"
                    | "anteriormente"
                    | "atualmente"
            ))
    {
        return None;
    }
    let spans = word_spans(text);
    if spans.len() != tokens.len() {
        return None;
    }
    let (start, len) = spans[end - 1];
    Some(text[..start + len].trim().to_string())
}

/// Bind only an adjacent, unambiguous explicit state subject. An immediately
/// competing subject makes the reference unresolved rather than guessing.
#[derive(Default)]
pub(crate) struct StatePronounContext {
    previous: Option<String>,
    preceding: Option<String>,
}

impl StatePronounContext {
    pub(crate) fn observe(&mut self, text: &str) -> Option<String> {
        let resolved = if starts_state_pronoun(text) {
            self.previous.as_ref().and_then(|subject| {
                if self
                    .preceding
                    .as_ref()
                    .is_some_and(|other| tokens_of(other) != tokens_of(subject))
                {
                    return None;
                }
                let tokens = tokens_of(text);
                let head = tokens_of(subject);
                let compatible = matches!(
                    (tokens[0].as_str(), head[0].as_str()),
                    ("it", "the") | ("ele", "o") | ("ela", "a")
                );
                if !compatible {
                    return None;
                }
                let (start, len) = *word_spans(text).first()?;
                let candidate = format!("{subject} {}", text[start + len..].trim());
                explicit_state_subject(&candidate).map(|_| candidate)
            })
        } else {
            None
        };
        let next = explicit_state_subject(resolved.as_deref().unwrap_or(text));
        self.preceding = self.previous.take();
        self.previous = next;
        resolved
    }
}

/// Resolve a narrow form of subject ellipsis: an explicitly coordinated
/// negative auxiliary followed by a predicate, with a simple subject in the
/// immediately preceding clause. Never cross a sentence or document boundary.
/// The returned prefix is copied verbatim from the antecedent, not generated.
pub(crate) fn inherited_subject(left: &str, right: &str) -> Option<String> {
    let left = left.trim().trim_end_matches(',').trim();
    let right = right.trim();
    if left.contains(['"', '\u{201c}', '\u{201d}', ';', ':', ','])
        || right.contains(['"', '\u{201c}', '\u{201d}', ':'])
    {
        return None;
    }
    let left_tokens = tokens_of(left);
    let right_tokens = tokens_of(right);
    let mut rhs = right_tokens.as_slice();
    if rhs
        .first()
        .is_some_and(|t| matches!(t.as_str(), "but" | "and" | "mas" | "e"))
    {
        rhs = &rhs[1..];
    }
    let negative_aux = rhs.len() >= 3
        && ((matches!(
            rhs[0].as_str(),
            "did" | "does" | "do" | "is" | "was" | "are" | "were" | "has" | "have" | "had"
        ) && rhs[1] == "not")
            || (matches!(rhs[0].as_str(), "is" | "was" | "are" | "were")
                && rhs[1] == "no"
                && rhs[2] == "longer")
            || (rhs[0] == "nao"
                && matches!(rhs[1].as_str(), "foi" | "esta" | "estava" | "tem" | "tinha")));
    if !negative_aux
        || left_tokens.iter().any(|t| {
            matches!(
                t.as_str(),
                "if" | "unless"
                    | "when"
                    | "that"
                    | "said"
                    | "says"
                    | "claimed"
                    | "reported"
                    | "might"
                    | "could"
                    | "would"
                    | "maybe"
                    | "se"
                    | "caso"
                    | "quando"
                    | "que"
                    | "disse"
                    | "afirmou"
                    | "talvez"
                    | "poderia"
                    | "and"
                    | "or"
                    | "but"
                    | "e"
                    | "ou"
                    | "mas"
            )
        })
        || has_normative_condition(left)
    {
        return None;
    }
    let verb = left_tokens.iter().position(|t| {
        matches!(
            t.as_str(),
            "is" | "was"
                | "are"
                | "were"
                | "has"
                | "have"
                | "had"
                | "did"
                | "foi"
                | "esta"
                | "estava"
                | "tem"
                | "tinha"
        ) || (t.len() >= 4 && t.ends_with("ed"))
    })?;
    // A short determiner+noun phrase, or a named/code-qualified subject.
    if !(1..=8).contains(&verb) {
        return None;
    }
    let subject = &left_tokens[..verb];
    let determined = matches!(subject[0].as_str(), "the" | "a" | "an" | "o" | "um" | "uma")
        && subject.len() >= 2;
    let identifier = subject.len() >= 2 && subject[1].chars().any(|c| c.is_ascii_digit());
    if !determined && !identifier {
        return None;
    }
    // Block prepositional phrases, embedded clauses, and coordinated subjects.
    if subject
        .iter()
        .skip(1)
        .any(|t| PROP_STOPWORDS.contains(&t.as_str()) || is_negation(t))
    {
        return None;
    }
    let spans = word_spans(left);
    if spans.len() != left_tokens.len() {
        return None;
    }
    let (start, len) = *spans.get(verb - 1)?;
    Some(left[..start + len].to_string())
}

fn match_clause(
    proposition: &[String],
    facts: &ClauseFacts,
    asks_rule: bool,
    criterion_context: bool,
) -> Option<EvidenceItem> {
    if proposition.is_empty()
        || facts.modality == "interrogative"
        || facts.modality == "conditional"
        || facts.modality == "hypothetical"
        || (facts.modality == "normative_rule" && !asks_rule && !criterion_context)
    {
        return None;
    }
    let mut matched = Vec::new();
    let mut hit: BTreeSet<usize> = BTreeSet::new();
    let mut cues: BTreeSet<usize> = BTreeSet::new();
    let mut antonym: Option<String> = None;
    let emphatic = emphatic_negation_spans(&facts.tokens);
    let matches = if criterion_context {
        token_matches
    } else {
        factual_token_matches
    };
    for (index, token) in proposition.iter().enumerate() {
        if let Some(position) = facts
            .tokens
            .iter()
            .position(|candidate| matches(candidate, token))
        {
            hit.insert(index);
            matched.push(token.clone());
            if let Some(cue) =
                negation_position(&facts.tokens, position, facts.portuguese, &emphatic)
            {
                cues.insert(cue);
            }
            continue;
        }
        for opposite in antonyms_of(token) {
            if let Some(position) = facts
                .tokens
                .iter()
                .position(|candidate| matches(candidate, opposite))
            {
                hit.insert(index);
                matched.push(token.clone());
                antonym = Some(opposite.to_string());
                if let Some(cue) =
                    negation_position(&facts.tokens, position, facts.portuguese, &emphatic)
                {
                    cues.insert(cue);
                }
                break;
            }
        }
    }
    let negations = cues.len();
    let polarity_marked = negations > 0 || antonym.is_some();
    let flips = negations + usize::from(antonym.is_some());
    if hit.is_empty() {
        return None;
    }
    let coverage = hit.len() as f64 / proposition.len() as f64;
    let mut item = EvidenceItem::new("", "neutral");
    item.matched = matched;
    item.antonym = antonym;
    item.negations = negations;
    item.source = facts.source.clone();
    item.temporal = facts.temporal.to_string();
    item.modality = facts.modality.to_string();
    item.coverage = coverage;
    // Factual lexical attribution requires coverage of every content token.
    // Negation of an unrelated predicate cannot compensate for a missing one.
    // The criterion-specific legacy anaphor rule is separate from factual
    // attribution, where a state pronoun must have a bound antecedent.
    let head_matched = hit.contains(&0);
    let on_topic = if !criterion_context {
        coverage == 1.0
    } else {
        coverage >= 0.75
            || (head_matched && coverage >= 0.5 && polarity_marked)
            || (criterion_context && coverage >= 0.5 && facts.has_anaphor && proposition.len() <= 2)
    };
    if !on_topic {
        return Some(item);
    }
    item.role = if flips.is_multiple_of(2) {
        "supports".to_string()
    } else {
        "contradicts".to_string()
    };
    Some(item)
}

fn proposition_is_negated(proposition: &str) -> bool {
    let tokens = tokens_of(proposition);
    let portuguese = crate::noul_v93::is_portuguese_clause(&tokens, proposition);
    !emphatic_negation_spans(&tokens).is_empty()
        || (0..tokens.len()).any(|index| contextual_negation(&tokens, index, portuguese))
}

fn temporal_rank_label(label: &str) -> u8 {
    match label {
        "past" => 0,
        "unspecified" => 1,
        "current" => 2,
        "future" => 3,
        _ => 1,
    }
}

/// Analyse a state against a proposition. Always returns evidence, even when it
/// is insufficient: the caller decides how to report that.
pub fn analyze(state: &str, proposition: &str) -> NoulEvidence {
    analyze_for_purpose(state, proposition, false)
}

/// A policy can be relevant to an action criterion without establishing that
/// its antecedent occurred. Keep this path separate from factual NOUL claims.
pub(crate) fn analyze_criterion(state: &str, proposition: &str) -> NoulEvidence {
    analyze_for_purpose(state, proposition, true)
}

fn analyze_for_purpose(state: &str, proposition: &str, criterion_context: bool) -> NoulEvidence {
    if !criterion_context {
        if document_property_conflict(state, proposition) {
            let tokens = proposition_tokens(proposition);
            let mut supporting = Vec::new();
            let mut contradicting = Vec::new();
            let mut neutral = Vec::new();
            for statement in document_property_statements(state, proposition).unwrap_or_default() {
                let relation = atomic_numeric_interval_relation(statement, proposition)
                    .and_then(|v| match v {
                        QuantitativeVerdict::True => Some(true),
                        QuantitativeVerdict::False => Some(false),
                        _ => None,
                    })
                    .or_else(|| atomic_binary_state_relation(statement, proposition));
                let mut item = EvidenceItem::new(
                    statement,
                    match relation {
                        Some(true) => "supports",
                        Some(false) => "contradicts",
                        None => "neutral",
                    },
                );
                item.matched = tokens.clone();
                item.coverage = 1.0;
                match relation {
                    Some(true) => supporting.push(item),
                    Some(false) => contradicting.push(item),
                    None => neutral.push(item),
                };
            }
            return NoulEvidence {
                proposition: proposition.trim().to_string(),
                proposition_tokens: tokens,
                supporting,
                contradicting,
                neutral,
                coverage: 1.0,
                sufficient: true,
                conflict: ConflictKind::SelfContradiction,
                resolved: None,
                reason: "typed_document_property_conflict".into(),
            };
        }
        // Symbolic operators are semantic content, not lexical punctuation.
        // Use the same bounded proof as the quantitative engine, including
        // its abstention on unsupported scope or incomplete measurements.
        let quantitative = if crate::quantity::has_symbolic_numeric_comparison(state)
            || crate::quantity::has_symbolic_numeric_comparison(proposition)
        {
            Some((
                crate::quantity::symbolic_measurement_relation(state, proposition).verdict,
                "symbolic_measurement_relation",
                "symbolic_measurement_unresolved",
            ))
        } else {
            atomic_numeric_interval_relation(state, proposition).map(|verdict| {
                (
                    verdict,
                    "natural_measurement_relation",
                    "natural_measurement_unresolved",
                )
            })
        };
        if let Some((verdict, resolved_reason, unresolved_reason)) = quantitative {
            use crate::quantity::QuantitativeVerdict;
            let tokens = proposition_tokens(proposition);
            let role = match verdict {
                QuantitativeVerdict::True => "supports",
                QuantitativeVerdict::False => "contradicts",
                _ => "neutral",
            };
            let sufficient = role != "neutral";
            let mut item = EvidenceItem::new(state, role);
            if sufficient {
                item.matched = tokens.clone();
                item.coverage = 1.0;
            }
            return NoulEvidence {
                proposition: proposition.trim().to_string(),
                proposition_tokens: tokens,
                supporting: if role == "supports" {
                    vec![item.clone()]
                } else {
                    vec![]
                },
                contradicting: if role == "contradicts" {
                    vec![item.clone()]
                } else {
                    vec![]
                },
                neutral: if sufficient { vec![] } else { vec![item] },
                coverage: if sufficient { 1.0 } else { 0.0 },
                sufficient,
                conflict: ConflictKind::None,
                resolved: None,
                reason: if sufficient {
                    resolved_reason
                } else {
                    unresolved_reason
                }
                .to_string(),
            };
        }
        if let Some(evidence) = atomic_denial_conflict(state, proposition) {
            let tokens = proposition_tokens(proposition);
            let (contradicting, supporting) = evidence
                .into_iter()
                .map(|evidence| {
                    let mut item = EvidenceItem::new(
                        evidence.text,
                        if evidence.supports {
                            "supports"
                        } else {
                            "contradicts"
                        },
                    );
                    item.matched = tokens.clone();
                    item.coverage = 1.0;
                    item.negations = usize::from(evidence.negated);
                    item
                })
                .partition(|item| item.role == "contradicts");
            return NoulEvidence {
                proposition: proposition.trim().to_string(),
                proposition_tokens: tokens,
                supporting,
                contradicting,
                neutral: vec![],
                coverage: 1.0,
                sufficient: true,
                conflict: ConflictKind::SelfContradiction,
                resolved: None,
                reason: "atomic_denial_conflict".to_string(),
            };
        }
        if let Some(result) = compound_binary_claim_result(state, proposition) {
            let tokens = proposition_tokens(proposition);
            let (role, sufficient, reason) = match result {
                BinaryConstraintResult::Entailed(true) => {
                    ("supports", true, "compound_binary_entailment")
                }
                BinaryConstraintResult::Entailed(false) => {
                    ("contradicts", true, "compound_binary_entailment")
                }
                BinaryConstraintResult::Inconsistent => {
                    ("neutral", false, "compound_binary_inconsistent")
                }
                BinaryConstraintResult::Undetermined => {
                    ("neutral", false, "compound_binary_undetermined")
                }
                BinaryConstraintResult::BudgetExhausted => {
                    ("neutral", false, "compound_binary_budget_exhausted")
                }
            };
            let mut item = EvidenceItem::new(state, role);
            item.modality = "joint_inference".to_string();
            if sufficient {
                item.matched = tokens.clone();
                item.coverage = 1.0;
            }
            return NoulEvidence {
                proposition: proposition.trim().to_string(),
                proposition_tokens: tokens,
                supporting: if role == "supports" {
                    vec![item.clone()]
                } else {
                    vec![]
                },
                contradicting: if role == "contradicts" {
                    vec![item.clone()]
                } else {
                    vec![]
                },
                neutral: if !sufficient { vec![item] } else { vec![] },
                coverage: if sufficient { 1.0 } else { 0.0 },
                sufficient,
                conflict: ConflictKind::None,
                resolved: None,
                reason: reason.to_string(),
            };
        }
        if grouped_binary_fallback_blocked(&[state], proposition) {
            let mut item = EvidenceItem::new(state, "neutral");
            item.modality = "joint_inference".to_string();
            return NoulEvidence {
                proposition: proposition.trim().to_string(),
                proposition_tokens: proposition_tokens(proposition),
                supporting: Vec::new(),
                contradicting: Vec::new(),
                neutral: vec![item],
                coverage: 0.0,
                sufficient: false,
                conflict: ConflictKind::None,
                resolved: None,
                reason: "grouped_binary_scope_unverified".to_string(),
            };
        }
        if let Some((entailed, negated, reason)) =
            binary_disjunction_elimination(state, proposition)
                .map(|value| (value, false, "binary_disjunction_elimination"))
                .or_else(|| {
                    atomic_device_origin_relation(state, proposition).map(|(entailed, negated)| {
                        (entailed, negated, "atomic_device_origin_relation")
                    })
                })
                .or_else(|| {
                    atomic_certificate_status_relation(state, proposition).map(
                        |(entailed, negated)| {
                            (entailed, negated, "atomic_certificate_status_relation")
                        },
                    )
                })
                .or_else(|| {
                    atomic_beneficiary_recurrence_relation(state, proposition).map(
                        |(entailed, negated)| {
                            (entailed, negated, "atomic_beneficiary_recurrence_relation")
                        },
                    )
                })
                .or_else(|| {
                    atomic_duplicate_settlement_relation(state, proposition).map(
                        |(entailed, negated)| {
                            (entailed, negated, "atomic_duplicate_settlement_relation")
                        },
                    )
                })
                .or_else(|| {
                    atomic_renewal_termination_relation(state, proposition).map(
                        |(entailed, negated)| {
                            (entailed, negated, "atomic_renewal_termination_relation")
                        },
                    )
                })
                .or_else(|| {
                    atomic_irregular_action_relation(state, proposition).map(
                        |(entailed, negated)| {
                            (
                                entailed,
                                negated,
                                if !entailed && negated {
                                    "atomic_irregular_past_denial"
                                } else {
                                    "atomic_irregular_action_relation"
                                },
                            )
                        },
                    )
                })
                .or_else(|| {
                    atomic_quantified_object_denial(state, proposition).then_some((
                        false,
                        true,
                        "atomic_quantified_object_denial",
                    ))
                })
                .or_else(|| {
                    atomic_event_class_denial(state, proposition).then_some((
                        false,
                        true,
                        "atomic_event_class_denial",
                    ))
                })
        {
            let tokens = proposition_tokens(proposition);
            let mut item =
                EvidenceItem::new(state, if entailed { "supports" } else { "contradicts" });
            item.modality = if reason != "binary_disjunction_elimination" {
                "asserted"
            } else {
                "joint_inference"
            }
            .to_string();
            if negated {
                item.negations = 1;
            }
            item.matched = tokens.clone();
            item.coverage = 1.0;
            return NoulEvidence {
                proposition: proposition.trim().to_string(),
                proposition_tokens: tokens,
                supporting: if entailed { vec![item.clone()] } else { vec![] },
                contradicting: if entailed { vec![] } else { vec![item] },
                neutral: vec![],
                coverage: 1.0,
                sufficient: true,
                conflict: ConflictKind::None,
                resolved: None,
                reason: reason.to_string(),
            };
        }
    }
    let asks_rule = has_normative_condition(proposition);
    let query_window = (!criterion_context)
        .then(|| explicit_state_query_window(proposition))
        .flatten();
    let current_content = query_window.and_then(|_| current_binary_state_content(proposition));
    let proposition_tokens = proposition_tokens(current_content.as_deref().unwrap_or(proposition));
    let claim_surface = tokens_of(proposition);
    let binary_claim = binary_clause(&claim_surface);
    let clauses = split_clauses(state);
    let mut parsed: Vec<(usize, EvidenceItem)> = Vec::new();
    let mut neutral: Vec<EvidenceItem> = Vec::new();
    let mut last_correction: Option<usize> = None;
    let mut pronouns = StatePronounContext::default();
    let recipient_sentences: BTreeSet<&str> = if !criterion_context && proposition.contains(" to ")
    {
        state.split(". ").map(atomic_conflict_surface).collect()
    } else {
        BTreeSet::new()
    };

    for (index, (clause, subject)) in clauses.iter().enumerate() {
        let mut resolved = if !criterion_context {
            subject
                .as_ref()
                .map(|subject| format!("{subject} {clause}"))
        } else {
            None
        };
        if !criterion_context {
            let inferred = pronouns.observe(resolved.as_deref().unwrap_or(clause));
            if inferred.is_some() {
                resolved = inferred;
            }
            if starts_state_pronoun(clause) && resolved.is_none() {
                let facts = clause_facts(clause);
                let mut item = EvidenceItem::new(clause, "neutral");
                item.modality = facts.modality.to_string();
                item.temporal = facts.temporal.to_string();
                item.source = facts.source;
                neutral.push(item);
                continue;
            }
        }
        let facts = clause_facts(resolved.as_deref().unwrap_or(clause));
        if query_window.is_some_and(|window| {
            !state_time_matches(resolved.as_deref().unwrap_or(clause), window)
        }) {
            let mut item = EvidenceItem::new(clause, "neutral");
            item.modality = facts.modality.to_string();
            item.temporal = facts.temporal.to_string();
            item.source = facts.source;
            neutral.push(item);
            continue;
        }
        if facts.correction
            && criterion_context
            && facts.modality != "interrogative"
            && facts.modality != "hypothetical"
            && facts.modality != "conditional"
        {
            last_correction = Some(index);
        }
        // A complete original sentence with a recipient may prove an irregular
        // past denial even inside a mixed record. Do not apply this shortcut
        // to reconstructed, contrast-split or interrogative fragments.
        let recipient_relation = if !criterion_context
            && resolved.is_none()
            && clause.contains(" to ")
            && recipient_sentences.contains(clause.as_str())
        {
            atomic_irregular_action_relation(clause, proposition).map(|(_, negated)| {
                // The final attribution pass restores claim negation once.
                let mut item =
                    EvidenceItem::new(clause, if negated { "contradicts" } else { "supports" });
                item.matched = proposition_tokens.clone();
                item.coverage = 1.0;
                item.negations = usize::from(negated);
                item
            })
        } else {
            None
        };
        match recipient_relation
            .or_else(|| {
                binary_claim
                    .as_ref()
                    .and_then(|claim| binary_relation(claim, &facts, &proposition_tokens))
            })
            .or_else(|| match_clause(&proposition_tokens, &facts, asks_rule, criterion_context))
        {
            Some(mut item) => {
                // Use the same entity-scope guard as the relation engine. A
                // nearly identical statement about a different scoped ID is
                // neither proof nor refutation. Keep its original excerpt and
                // matched tokens as contextual evidence.
                if !criterion_context
                    && (crate::noul_v93::has_scoped_entity_conflict(
                        resolved.as_deref().unwrap_or(clause),
                        proposition,
                    ) || crate::noul_v93::detect_role_swap(
                        resolved.as_deref().unwrap_or(clause),
                        proposition,
                    ) || portuguese_action_scope_unverified(
                        resolved.as_deref().unwrap_or(clause),
                        proposition,
                    ) || device_origin_scope_conflict(
                        resolved.as_deref().unwrap_or(clause),
                        proposition,
                    ))
                {
                    // The reverse action neither proves this claim nor, in
                    // general, disproves it: both directed actions can occur.
                    // Do not turn lexical coverage into decisive attribution.
                    item.role = "neutral".to_string();
                } else if !criterion_context
                    && facts.modality == "asserted"
                    && facts.source.is_none()
                    && crate::quantity::explicit_count_mismatch(clause, proposition)
                {
                    item.role = "contradicts".to_string();
                    // The exact count parser proves full scope agreement even
                    // when the count words and grammatical number differ.
                    item.matched = proposition_tokens.clone();
                    item.coverage = 1.0;
                }
                item.clause = clause.trim().to_string();
                // A correction can withdraw an earlier factual assertion only
                // if the correction itself addresses the current proposition.
                if facts.correction
                    && !criterion_context
                    && matches!(item.role.as_str(), "supports" | "contradicts")
                {
                    last_correction = Some(index);
                }
                parsed.push((index, item));
            }
            None => {
                let mut item = EvidenceItem::new(clause, "neutral");
                item.modality = facts.modality.to_string();
                item.temporal = facts.temporal.to_string();
                item.source = facts.source.clone();
                neutral.push(item);
            }
        }
    }

    let mut supporting: Vec<EvidenceItem> = Vec::new();
    let mut contradicting: Vec<EvidenceItem> = Vec::new();
    let mut opposed_before_correction = false;
    let mut settled_before_correction: Option<bool> = None;

    for (index, item) in parsed {
        let after_correction = last_correction.map(|mark| index >= mark).unwrap_or(true);
        if !after_correction {
            if item.role == "supports" || item.role == "contradicts" {
                opposed_before_correction = true;
                settled_before_correction = Some(item.role == "supports");
            }
            neutral.push(EvidenceItem {
                role: "neutral".to_string(),
                ..item
            });
            continue;
        }
        match item.role.as_str() {
            "supports" => supporting.push(item),
            "contradicts" => contradicting.push(item),
            _ => neutral.push(item),
        }
    }

    let sufficient = !supporting.is_empty() || !contradicting.is_empty();
    let mut conflict = ConflictKind::None;
    let mut resolved: Option<bool> = None;
    let mut reason = if sufficient {
        "proposition_is_addressed_by_the_state".to_string()
    } else {
        "no_clause_addresses_the_proposition".to_string()
    };

    if sufficient && !supporting.is_empty() && !contradicting.is_empty() {
        if let Some(mark) = last_correction {
            // The post-correction side is the current claim; earlier evidence is
            // explicitly withdrawn, so this is not an unresolved contradiction.
            let _ = mark;
            conflict = ConflictKind::Correction;
            // Both sides survived because each has clauses after the marker; in
            // that case the marker did not settle anything.
            resolved = None;
            reason = "a_correction_marker_left_both_sides_standing".to_string();
        } else {
            let support_rank = supporting
                .iter()
                .map(|item| temporal_rank_label(&item.temporal))
                .max()
                .unwrap_or(1);
            let contradict_rank = contradicting
                .iter()
                .map(|item| temporal_rank_label(&item.temporal))
                .max()
                .unwrap_or(1);
            let support_explicit = supporting.iter().any(|item| item.temporal != "unspecified");
            let contradict_explicit = contradicting
                .iter()
                .any(|item| item.temporal != "unspecified");
            if support_explicit && contradict_explicit && support_rank != contradict_rank {
                conflict = ConflictKind::TemporalChange;
                resolved = Some(support_rank > contradict_rank);
                reason = "temporal_scope_supersedes_the_earlier_claim".to_string();
            } else {
                let support_sources: BTreeSet<String> = supporting
                    .iter()
                    .filter_map(|item| item.source.clone())
                    .collect();
                let contradict_sources: BTreeSet<String> = contradicting
                    .iter()
                    .filter_map(|item| item.source.clone())
                    .collect();
                let distinct_sources = !support_sources.is_empty()
                    && !contradict_sources.is_empty()
                    && support_sources.is_disjoint(&contradict_sources);
                conflict = if distinct_sources {
                    ConflictKind::SourceDisagreement
                } else {
                    ConflictKind::SelfContradiction
                };
                reason = if distinct_sources {
                    "named_sources_disagree".to_string()
                } else {
                    "the_state_supports_and_denies_the_proposition".to_string()
                };
            }
        }
    } else if sufficient && supporting.is_empty() && !contradicting.is_empty() {
        reason = "every_addressing_clause_denies_the_proposition".to_string();
        if last_correction.is_some() && opposed_before_correction {
            conflict = ConflictKind::Correction;
            resolved = Some(false);
        }
    } else if sufficient && !supporting.is_empty() && contradicting.is_empty() {
        reason = "every_addressing_clause_supports_the_proposition".to_string();
        if last_correction.is_some() && opposed_before_correction {
            conflict = ConflictKind::Correction;
            resolved = Some(true);
        }
    }
    let _ = settled_before_correction;

    // Matching strips proposition negation, so restore its polarity exactly
    // once for both the final outcome and the auditable clause roles. A
    // temporal resolution or correction must also be inverted.
    if sufficient && proposition_is_negated(proposition) {
        if let Some(value) = resolved {
            resolved = Some(!value);
        } else if !supporting.is_empty() && contradicting.is_empty() {
            resolved = Some(false);
            reason = "proposition_negation_inverts_support".to_string();
        } else if supporting.is_empty() && !contradicting.is_empty() {
            resolved = Some(true);
            reason = "proposition_negation_inverts_denial".to_string();
        }
        std::mem::swap(&mut supporting, &mut contradicting);
        for item in &mut supporting {
            item.role = "supports".to_string();
        }
        for item in &mut contradicting {
            item.role = "contradicts".to_string();
        }
    }

    let coverage = supporting
        .iter()
        .chain(contradicting.iter())
        .map(|item| item.coverage)
        .fold(0.0f64, f64::max);

    NoulEvidence {
        proposition: proposition.trim().to_string(),
        proposition_tokens,
        supporting,
        contradicting,
        neutral,
        coverage,
        sufficient,
        conflict,
        resolved,
        reason,
    }
}

/// Build the runtime assessment used by `evaluate_dynamic_noul`.
pub fn assess(state: &str, proposition: &str) -> NoulEvidence {
    analyze(state, proposition)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARCEL: &str = "The parcel was not delivered. The carrier says the address was wrong; the customer confirms the address is correct.";

    #[test]
    fn named_payment_denial_preserves_direction_and_participant_identity() {
        for (evidence, claim, expected) in [
            (
                "Daniel did not pay Maria.",
                "Daniel paid Maria",
                Some((false, true)),
            ),
            (
                "Maria was not paid by Daniel.",
                "Daniel paid Maria",
                Some((false, true)),
            ),
            (
                "Daniel paid Maria.",
                "Maria was paid by Daniel",
                Some((true, false)),
            ),
            (
                "Daniel did not pay Maria.",
                "Maria was not paid by Daniel",
                Some((true, true)),
            ),
            ("Maria did not pay Daniel.", "Daniel paid Maria", None),
            ("Daniel did not pay Mariana.", "Daniel paid Maria", None),
            (
                "Daniel did not pay Maria yesterday.",
                "Daniel paid Maria",
                None,
            ),
            ("If Daniel did not pay Maria.", "Daniel paid Maria", None),
            (
                "Daniel did not pay Maria USD 20.",
                "Daniel paid Maria",
                None,
            ),
            ("Daniel did not pay Maria?", "Daniel paid Maria", None),
        ] {
            assert_eq!(
                atomic_irregular_action_relation(evidence, claim),
                expected,
                "{evidence} / {claim}"
            );
            if let Some((entailed, _)) = expected {
                assert_eq!(
                    analyze(evidence, claim).outcome().0,
                    if entailed { "affirmative" } else { "negative" }
                );
            }
        }
    }

    #[test]
    fn passive_recipient_permutations_are_contextual() {
        let claim = "Clara sent Daniel to Maria";
        for reversed in [
            "Maria was sent to Daniel by Clara.",
            "Daniel was sent to Clara by Maria.",
            "Clara was sent to Maria by Daniel.",
            "Maria was not sent to Daniel by Clara.",
        ] {
            let result = analyze(reversed, claim);
            assert_eq!(result.outcome().0, "insufficient", "{reversed}: {result:?}");
            assert!(result.supporting.is_empty() && result.contradicting.is_empty());
            let mixed = analyze(&format!("{reversed} {claim}."), claim);
            assert_eq!(mixed.outcome().0, "affirmative", "{mixed:?}");
            assert_eq!(mixed.supporting.len(), 1);
        }
        assert_eq!(
            analyze("Daniel was sent to Maria by Clara.", claim)
                .outcome()
                .0,
            "affirmative"
        );
        assert_eq!(
            analyze("Daniel was not sent to Maria by Clara.", claim)
                .outcome()
                .0,
            "negative"
        );
    }

    #[test]
    fn passive_recipient_actions_preserve_polarity_and_scope() {
        for (base, past, participle) in [
            ("send", "sent", "sent"),
            ("give", "gave", "given"),
            ("lend", "lent", "lent"),
            ("bring", "brought", "brought"),
            ("sell", "sold", "sold"),
        ] {
            let active = format!("The clerk {past} the parcel to Daniel");
            let denial = format!("The clerk did not {base} the parcel to Daniel");
            let passive = format!("The parcel was {participle} to Daniel by the clerk");
            let passive_denial = format!("The parcel was not {participle} to Daniel by the clerk");
            for (evidence, claim, expected, negated) in [
                (&passive, &active, true, false),
                (&active, &passive, true, false),
                (&passive_denial, &active, false, true),
                (&denial, &passive, false, true),
                (&passive_denial, &denial, true, true),
                (&passive, &denial, false, false),
            ] {
                assert_eq!(
                    atomic_irregular_action_relation(evidence, claim),
                    Some((expected, negated)),
                    "{evidence} / {claim}"
                );
                assert_eq!(
                    analyze(evidence, claim).outcome().0,
                    if expected { "affirmative" } else { "negative" }
                );
            }
            assert_eq!(
                analyze(&format!("The lamp is on. {passive_denial}."), &active)
                    .outcome()
                    .0,
                "negative"
            );
            assert_eq!(
                analyze(&format!("{active}. {passive_denial}."), &active)
                    .outcome()
                    .0,
                "conflicting"
            );
            for unrelated in [
                format!("The parcel was not {participle} to David by the clerk"),
                format!("The parcel was not {participle} to Daniel by the manager"),
                format!("The letter was not {participle} to Daniel by the clerk"),
                format!("The parcel was not {participle} to Daniel"),
                format!("The parcel was not {participle} to Daniel by the clerk yesterday"),
                format!("If the parcel was not {participle} to Daniel by the clerk"),
            ] {
                assert_eq!(
                    atomic_irregular_action_relation(&unrelated, &active),
                    None,
                    "{unrelated}"
                );
            }
        }
    }

    #[test]
    fn atomic_action_options_require_complements_and_unanimous_proof() {
        use crate::quantity::SymbolicOptionProof::*;
        let positive = "The librarian gave the book to Clara";
        let negative = "The librarian did not give the book to Clara";
        let options = [negative, positive];
        let passive = "The book was given to Clara by the librarian.";
        let denial = "The book was not given to Clara by the librarian.";
        assert_eq!(atomic_action_options(&[positive], &options), Unique(1));
        assert_eq!(atomic_action_options(&[passive], &options), Unique(1));
        assert_eq!(atomic_action_options(&[denial], &options), Unique(0));
        assert_eq!(
            atomic_action_options(&[negative, denial], &options),
            Unique(0)
        );
        assert_eq!(
            atomic_action_options(&[passive], &[positive, negative]),
            Unique(0)
        );
        assert_eq!(
            atomic_action_options(&[passive, denial], &options),
            Unresolved
        );
        for foreign in [
            "The book was given to David by the librarian.",
            "The book was given to Clara by the manager.",
            "The letter was given to Clara by the librarian.",
            "The librarian asked whether the book was given to Clara.",
            "If the librarian gave the book to Clara.",
            "The book was given to Clara by the librarian yesterday.",
            "The book was given to Clara by the librarian?",
        ] {
            assert_eq!(
                atomic_action_options(&[foreign], &options),
                Unresolved,
                "{foreign}"
            );
            assert_eq!(
                atomic_action_options(&[passive, foreign], &options),
                Unresolved,
                "{foreign}"
            );
        }
        assert_eq!(
            atomic_action_options(
                &[passive],
                &[positive, "The librarian gave the book to David"]
            ),
            NotApplicable
        );
        assert_eq!(
            atomic_action_options(&[passive], &[positive, positive]),
            NotApplicable
        );
        assert_eq!(
            atomic_action_options(&[passive], &[positive, negative, "The book is open"]),
            NotApplicable
        );
    }

    #[test]
    fn regular_action_frames_preserve_roles_and_polarity() {
        use crate::quantity::SymbolicOptionProof::*;
        for &(base, past, _) in REGULAR_ACTION_FORMS {
            let positive = format!("Clara {past} the equipment");
            let negative = format!("Clara did not {base} the equipment");
            let passive = format!("The equipment was {past} by Clara");
            let denial = format!("The equipment was not {past} by Clara");
            let options = [negative.as_str(), positive.as_str()];
            assert_eq!(
                atomic_irregular_action_relation(&passive, &positive),
                Some((true, false)),
                "{base}"
            );
            assert_eq!(
                atomic_irregular_action_relation(&denial, &positive),
                Some((false, true)),
                "{base}"
            );
            assert_eq!(
                atomic_action_options(&[&passive], &options),
                Unique(1),
                "{base}"
            );
            assert_eq!(
                atomic_action_options(&[&denial], &options),
                Unique(0),
                "{base}"
            );
            assert_eq!(
                atomic_action_options(&[&passive, &denial], &options),
                Unresolved,
                "{base}"
            );
            for foreign in [
                format!("The equipment was {past} by David"),
                format!("The vehicle was {past} by Clara"),
                format!("The equipment was {past} by Clara yesterday"),
                format!("If the equipment was {past} by Clara"),
                format!("The equipment was {past} by Clara?"),
            ] {
                assert_eq!(
                    atomic_action_options(&[&foreign], &options),
                    Unresolved,
                    "{foreign}"
                );
            }
        }
        let positive = "The courier delivered the package to David";
        let negative = "The courier did not deliver the package to David";
        let options = [negative, positive];
        assert_eq!(
            atomic_action_options(
                &["The package was delivered to David by the courier"],
                &options
            ),
            Unique(1)
        );
        assert_eq!(
            atomic_action_options(
                &["The package was not delivered to David by the courier"],
                &options
            ),
            Unique(0)
        );
        assert_eq!(
            atomic_action_options(
                &["The package was delivered to Clara by the courier"],
                &options
            ),
            Unresolved
        );
        assert_eq!(
            atomic_action_options(
                &["David was delivered to the package by the courier"],
                &options
            ),
            Unresolved
        );
    }

    #[test]
    fn portuguese_action_frames_preserve_voice_agreement_and_polarity() {
        use crate::quantity::SymbolicOptionProof::*;
        for &(base, active, masc_sg, fem_sg, masc_pl, fem_pl) in PT_ACTION_FORMS {
            let positive = format!("O tecnico {active} a valvula");
            let negative = format!("O tecnico nao {active} a valvula");
            let passive = format!("A valvula foi {fem_sg} pelo tecnico");
            let passive_denial = format!("A valvula nao foi {fem_sg} pelo tecnico");
            let options = [negative.as_str(), positive.as_str()];
            assert_eq!(
                atomic_irregular_action_relation(&passive, &positive),
                Some((true, false)),
                "{base}"
            );
            assert_eq!(
                atomic_irregular_action_relation(&passive_denial, &positive),
                Some((false, true)),
                "{base}"
            );
            assert_eq!(
                atomic_action_options(&[&passive], &options),
                Unique(1),
                "{base}"
            );
            assert_eq!(
                atomic_action_options(&[&passive_denial], &options),
                Unique(0),
                "{base}"
            );
            assert_eq!(
                atomic_action_options(&[&passive, &passive_denial], &options),
                Unresolved,
                "{base}"
            );

            let plural_m = format!("Os paineis foram {masc_pl} pelos tecnicos");
            let plural_f = format!("As valvulas foram {fem_pl} pelas tecnicas");
            let singular_m = format!("O painel foi {masc_sg} pelo tecnico");
            assert!(portuguese_action(&plural_m).is_some(), "{plural_m}");
            assert!(portuguese_action(&plural_f).is_some(), "{plural_f}");
            assert!(portuguese_action(&singular_m).is_some(), "{singular_m}");

            for foreign in [
                format!("A valvula foi {fem_sg} pela tecnica"),
                format!("O painel foi {masc_sg} pelo gerente"),
                format!("A bomba foi {fem_sg} pelo tecnico"),
                format!("A valvula foi {masc_sg} pelo tecnico"),
                format!("Se a valvula foi {fem_sg} pelo tecnico"),
                format!("A valvula foi {fem_sg} pelo tecnico ontem"),
                format!("A valvula foi {fem_sg} pelo tecnico?"),
            ] {
                assert_eq!(
                    atomic_action_options(&[&foreign], &options),
                    Unresolved,
                    "{foreign}"
                );
            }
        }
        let options = [
            "O tecnico nao inspecionou a valvula",
            "O tecnico inspecionou a valvula",
        ];
        assert_eq!(
            atomic_action_options(&["A valvula foi inspecionada pelo tecnico"], &options),
            Unique(1)
        );
        assert_eq!(
            atomic_action_options(&["A valvula nao foi inspecionada pelo tecnico"], &options),
            Unique(0)
        );
        assert_eq!(
            atomic_action_options(&["A valvula foi inspecionada pela tecnica"], &options),
            Unresolved
        );
    }

    #[test]
    fn portuguese_action_identity_requires_definite_reference_and_literal_accents() {
        use crate::quantity::SymbolicOptionProof::*;
        let positive = "O técnico reparou a válvula";
        let negative = "O técnico não reparou a válvula";
        let options = [negative, positive];
        assert_eq!(
            atomic_action_options(&["A válvula foi reparada pelo técnico."], &options),
            Unique(1)
        );
        assert_eq!(
            atomic_action_options(&["A válvula não foi reparada pelo técnico."], &options),
            Unique(0)
        );
        for record in [
            "Um técnico reparou a válvula.",
            "O técnico reparou uma válvula.",
            "Os técnicos reparou a válvula.",
            "A valvula foi reparada pelo técnico.",
            "A válvula foi reparada pelo tecnico.",
            "A válvula foram reparadas pelo técnico.",
        ] {
            assert_eq!(
                atomic_action_options(&[record], &options),
                Unresolved,
                "{record}"
            );
        }
        assert!(portuguese_action("Um técnico não reparou uma válvula").is_none());
        assert!(portuguese_action("Os técnicos não reparou a válvula").is_none());
        // Accent folding must not identify distinct lexical participants.
        assert_eq!(
            atomic_irregular_action_relation(
                "A secretaria foi inspecionada pelo técnico",
                "O técnico inspecionou a secretária"
            ),
            None
        );
        assert_eq!(
            atomic_action_options(
                &[positive],
                &[
                    "Um técnico não reparou uma válvula",
                    "Um técnico reparou uma válvula"
                ]
            ),
            NotApplicable
        );
    }

    #[test]
    fn portuguese_action_scope_guard_blocks_unverified_identity_in_attribution() {
        let claim = "O eletricista instalou a luminária";
        let valid = "O eletricista instalou a luminária.";
        for record in [
            "Um eletricista instalou a luminária.",
            "O eletricista instalou uma luminária.",
            "Os eletricistas instalou a luminária.",
            "Um eletricista não instalou a luminária.",
        ] {
            assert!(
                portuguese_action_scope_unverified(record, claim),
                "{record}"
            );
            let evidence = analyze(record, claim);
            assert_eq!(
                evidence.outcome().0,
                "insufficient",
                "{record}: {evidence:?}"
            );
            assert!(evidence.supporting.is_empty() && evidence.contradicting.is_empty());
            let mixed = analyze(&format!("{record} {valid}"), claim);
            assert_eq!(mixed.outcome().0, "affirmative", "{mixed:?}");
            assert_eq!(mixed.supporting.len(), 1);
        }
        assert!(!portuguese_action_scope_unverified(valid, claim));
        assert!(!portuguese_action_scope_unverified(
            "Um eletricista instalou a luminária",
            "Um eletricista instalou a luminária"
        ));
        assert!(!portuguese_action_scope_unverified(
            "Uma técnica reparou o painel",
            claim
        ));
    }

    #[test]
    fn expired_certificate_is_bounded_negative_evidence_for_current_active_status() {
        use crate::quantity::SymbolicOptionProof::*;
        let active = "Vendor B1 holds active SOC 2 Type II certification";
        let inactive = "Vendor B1 does not hold active SOC 2 Type II certification";
        let expired = "Vendor B1 SOC 2 Type II certification expired and is no longer active.";
        let expired_perfect =
            "Vendor B1 SOC 2 Type II certification has expired and is no longer active.";
        let passive = "Active SOC 2 Type II certification is held by Vendor B1.";
        assert_eq!(
            atomic_certificate_status_relation(active, active),
            Some((true, false))
        );
        assert_eq!(
            atomic_certificate_status_relation(expired, active),
            Some((false, true))
        );
        assert_eq!(
            atomic_certificate_status_relation(expired_perfect, active),
            Some((false, true))
        );
        assert_eq!(
            atomic_certificate_status_relation(expired, inactive),
            Some((true, true))
        );
        assert_eq!(
            atomic_certificate_status_relation(passive, active),
            Some((true, false))
        );
        assert_eq!(analyze(expired, active).outcome().0, "negative");
        assert_eq!(analyze(expired, inactive).outcome().0, "affirmative");
        for unrelated in [
            "Vendor C2 SOC 2 Type II certification expired and is no longer active",
            "Vendor B1 ISO 27001 certification expired and is no longer active",
            "If Vendor B1 SOC 2 Type II certification expires, onboarding must stop",
            "The auditor asked whether Vendor B1 holds active SOC 2 Type II certification",
        ] {
            let result = analyze(unrelated, active);
            assert_eq!(
                result.outcome().0,
                "insufficient",
                "{unrelated}: {result:?}"
            );
            assert!(result.supporting.is_empty() && result.contradicting.is_empty());
        }

        let options = [inactive, active];
        assert_eq!(
            atomic_certificate_status_options(&[expired], &options),
            Unique(0)
        );
        assert_eq!(
            atomic_certificate_status_options(&[active], &options),
            Unique(1)
        );
        assert_eq!(
            atomic_certificate_status_options(&[passive], &options),
            Unique(1)
        );
        assert_eq!(
            atomic_certificate_status_options(&[expired, active], &options),
            Unresolved
        );
        assert_eq!(
            atomic_certificate_status_options(
                &["Vendor C2 SOC 2 Type II certification expired and is no longer active"],
                &options,
            ),
            Unresolved
        );
        assert_eq!(
            atomic_certificate_status_options(
                &["Vendor B1 ISO 27001 certification expired and is no longer active"],
                &options,
            ),
            Unresolved
        );
        assert_eq!(
            atomic_certificate_status_options(
                &["If Vendor B1 SOC 2 Type II certification expires, onboarding must stop"],
                &options,
            ),
            Unresolved
        );
        assert_eq!(
            atomic_certificate_status_options(
                &["The auditor asked whether Vendor B1 holds active SOC 2 Type II certification"],
                &options,
            ),
            Unresolved
        );
        assert!(
            certificate_status("Vendor B1 SOC 2 Type II certification expired yesterday").is_none()
        );
        assert!(certificate_status(
            "Vendor B1 SOC 2 Type II certification expired and is no longer active for now"
        )
        .is_none());
    }

    #[test]
    fn certificate_options_ignore_only_parsed_foreign_vendor_records() {
        use crate::quantity::SymbolicOptionProof::*;
        let active = "Vendor P72 holds active ISO 27001 certification";
        let inactive = "Vendor P72 does not hold active ISO 27001 certification";
        let foreign = "Vendor P73 ISO 27001 certification expired and is no longer active.";
        let expired = "Vendor P72 ISO 27001 certification expired and is no longer active.";
        let options = [inactive, active];
        assert_eq!(
            atomic_certificate_status_options(&[foreign, active], &options),
            Unique(1)
        );
        assert_eq!(
            atomic_certificate_status_options(&[foreign, expired], &options),
            Unique(0)
        );
        assert_eq!(
            atomic_certificate_status_options(&[foreign, active, expired], &options),
            Unresolved
        );
        assert_eq!(
            atomic_certificate_status_options(&[foreign], &options),
            Unresolved
        );
        assert_eq!(
            atomic_certificate_status_options(
                &[
                    active,
                    "Vendor P72 holds active SOC 2 Type II certification"
                ],
                &options
            ),
            Unresolved
        );
        assert_eq!(
            atomic_certificate_status_options(
                &[active, "Vendor P73 holds active ISO 27001 certification?"],
                &options
            ),
            Unresolved
        );
    }

    #[test]
    fn pix_device_origin_paraphrases_preserve_client_scope_and_open_world() {
        use crate::quantity::SymbolicOptionProof::*;
        let positive =
            "O acesso de Cliente 000 ocorreu de um dispositivo incompatível com o histórico";
        let negative =
            "O acesso de Cliente 000 não ocorreu de um dispositivo incompatível com o histórico";
        let unseen = "O acesso foi realizado de um dispositivo nunca visto e incompatível com o histórico de Cliente 000.";
        let habitual = "O acesso foi realizado do dispositivo habitual de Cliente 000, já registrado anteriormente.";
        let denial = "O acesso não foi realizado de um dispositivo incompatível com o histórico de Cliente 000.";
        assert_eq!(
            atomic_device_origin_relation(unseen, positive),
            Some((true, false))
        );
        assert_eq!(
            atomic_device_origin_relation(habitual, positive),
            Some((false, true))
        );
        assert_eq!(
            atomic_device_origin_relation(denial, positive),
            Some((false, true))
        );
        assert_eq!(
            atomic_device_origin_relation(habitual, negative),
            Some((true, true))
        );
        assert_eq!(analyze(unseen, positive).outcome().0, "affirmative");
        assert_eq!(analyze(habitual, positive).outcome().0, "negative");
        assert_eq!(analyze(denial, positive).outcome().0, "negative");
        assert_eq!(analyze(habitual, negative).outcome().0, "affirmative");

        let options = [negative, positive];
        assert_eq!(atomic_device_origin_options(&[unseen], &options), Unique(1));
        assert_eq!(
            atomic_device_origin_options(&[habitual], &options),
            Unique(0)
        );
        assert_eq!(atomic_device_origin_options(&[denial], &options), Unique(0));
        assert_eq!(
            atomic_device_origin_options(
                &[
                    unseen,
                    "A seção 1.3 exige triagem de fraude quando o acesso ocorre de dispositivo incompatível com o histórico do cliente.",
                    "Cliente 000 afirma que a transferência Pix foi bloqueada e não saiu da conta.",
                ],
                &options,
            ),
            Unique(1)
        );
        assert_eq!(
            atomic_device_origin_options(
                &[unseen, "O acesso de Cliente 001 ocorreu de um dispositivo incompatível com o histórico"],
                &options,
            ),
            Unique(1)
        );
        assert_eq!(
            atomic_device_origin_options(
                &[
                    unseen,
                    "Se o acesso de Cliente 000 ocorreu de um dispositivo incompatível com o histórico, a operação deve passar por triagem.",
                ],
                &options,
            ),
            Unresolved
        );
        assert_eq!(
            atomic_device_origin_options(&[unseen, habitual], &options),
            Unresolved
        );
        for other_client in [
            "O acesso foi realizado de um dispositivo nunca visto e incompatível com o histórico de Cliente 001.",
            "O acesso de Cliente 001 ocorreu de um dispositivo incompatível com o histórico",
        ] {
            assert_eq!(device_origin_status(other_client).unwrap().client, "001");
            assert_eq!(atomic_device_origin_relation(other_client, positive), None);
            assert_eq!(atomic_device_origin_options(&[other_client], &options), Unresolved);
            assert_eq!(analyze(other_client, positive).outcome().0, "insufficient");
        }
        let cross_history = "O acesso de Cliente 000 ocorreu de um dispositivo incompatível com o histórico de Cliente 001";
        assert_eq!(device_origin_status(cross_history).unwrap().client, "000");
        assert_eq!(atomic_device_origin_relation(cross_history, positive), None);
        assert!(device_origin_scope_conflict(cross_history, positive));
        assert_eq!(analyze(cross_history, positive).outcome().0, "insufficient");
        for unrelated in [
            "A seção 1.3 exige triagem de fraude quando o acesso ocorre de dispositivo incompatível com o histórico do cliente.",
            "Se o acesso de Cliente 000 ocorreu de um dispositivo incompatível com o histórico, a operação deve passar por triagem.",
            "O analista perguntou se o acesso de Cliente 000 ocorreu de um dispositivo incompatível com o histórico.",
            "O acesso de Cliente 000 ocorreu de um dispositivo incompatível com o histórico?",
            "O acesso foi realizado do dispositivo habitual de Cliente 000, já registrado anteriormente, mas nunca visto.",
        ] {
            assert!(device_origin_status(unrelated).is_none(), "{unrelated}");
            assert_eq!(atomic_device_origin_relation(unrelated, positive), None, "{unrelated}");
            assert_eq!(atomic_device_origin_options(&[unrelated], &options), Unresolved, "{unrelated}");
            assert_eq!(analyze(unrelated, positive).outcome().0, "insufficient", "{unrelated}");
        }
    }

    #[test]
    fn pix_beneficiary_history_and_duplicate_settlement_are_entity_scoped() {
        let recurring = "O destinatário é um beneficiário recorrente de Cliente 000";
        let never_received =
            "O destinatário da transferência nunca havia recebido valores de Cliente 000.";
        assert_eq!(
            atomic_beneficiary_recurrence_relation(never_received, recurring),
            Some((false, true))
        );
        assert_eq!(analyze(never_received, recurring).outcome().0, "negative");
        assert_eq!(
            atomic_beneficiary_recurrence_relation(
                "O destinatário da transferência nunca havia recebido valores de Cliente 001.",
                recurring,
            ),
            None
        );
        assert_eq!(
            atomic_beneficiary_recurrence_relation(
                "Se o destinatário da transferência nunca havia recebido valores de Cliente 000.",
                recurring,
            ),
            None
        );
        assert_eq!(
            atomic_beneficiary_recurrence_relation(
                "O destinatário da transferência nunca havia recebido valores de Cliente 000?",
                recurring,
            ),
            None
        );

        let duplicate = "Two settled authorizations appear for merchant reference M-1";
        let single =
            "A single settled authorization for USD 157 appears under merchant reference M-1.";
        let two = "Two settled authorizations for USD 120 appear under merchant reference M-1.";
        assert_eq!(
            atomic_duplicate_settlement_relation(single, duplicate),
            Some((false, true))
        );
        assert_eq!(
            atomic_duplicate_settlement_relation(two, duplicate),
            Some((true, false))
        );
        assert_eq!(analyze(single, duplicate).outcome().0, "negative");
        assert_eq!(analyze(two, duplicate).outcome().0, "affirmative");
        for (record, expected) in [
            (
                "Exactly one settled authorization appears under merchant reference M-1.",
                Some((false, true)),
            ),
            (
                "Two settled authorizations were recorded under merchant reference M-1.",
                Some((true, false)),
            ),
            (
                "Exactly two settled authorizations appear for merchant reference M-1.",
                Some((true, false)),
            ),
            (
                "A single settled authorization appears under merchant reference M-1.",
                None,
            ),
            (
                "Exactly one settled authorization appears under merchant reference M-2.",
                None,
            ),
            (
                "Two pending authorizations were recorded under merchant reference M-1.",
                None,
            ),
            (
                "Exactly one settled authorization appears under merchant reference M-1?",
                None,
            ),
        ] {
            assert_eq!(
                atomic_duplicate_settlement_relation(record, duplicate),
                expected,
                "{record}"
            );
        }
        assert_eq!(
            atomic_duplicate_settlement_relation(
                "A single settled authorization for USD 157 appears under merchant reference M-2.",
                duplicate,
            ),
            None
        );
        for unrelated in [
            "A single settled authorization for USD 157 appears under merchant reference M-1?",
            "If a single settled authorization for USD 157 appears under merchant reference M-1",
            "A single settled authorization for USD 157 appeared under merchant reference M-1",
            "A single settled authorization for USD 157 appears under merchant reference M-1 and another is pending",
        ] {
            assert_eq!(
                atomic_duplicate_settlement_relation(unrelated, duplicate),
                None,
                "{unrelated}"
            );
        }
    }

    #[test]
    fn renewal_termination_relation_requires_exact_addendum_scope() {
        let claim = "The regional addendum terminates automatic renewal";
        let terminated =
            "The regional addendum terminates automatic renewal and requires a new signed order form.";
        let confirmed =
            "The regional addendum confirms automatic renewal for twelve months with 30 days notice.";
        assert_eq!(
            atomic_renewal_termination_relation(terminated, claim),
            Some((true, false))
        );
        assert_eq!(
            atomic_renewal_termination_relation(confirmed, claim),
            Some((false, true))
        );
        assert_eq!(analyze(terminated, claim).outcome().0, "affirmative");
        assert_eq!(analyze(confirmed, claim).outcome().0, "negative");
        assert_eq!(
            atomic_renewal_termination_relation(
                "The national addendum terminates automatic renewal and requires a new signed order form.",
                claim,
            ),
            None
        );
        assert_eq!(
            atomic_renewal_termination_relation(
                "If the regional addendum terminates automatic renewal and requires a new signed order form.",
                claim,
            ),
            None
        );
        assert_eq!(
            atomic_renewal_termination_relation(
                "The regional addendum confirms automatic renewal for twelve months with 30 days notice?",
                claim,
            ),
            None
        );
        assert!(atomic_denial_records_conflict(&[terminated, confirmed], claim).is_some());
    }

    #[test]
    fn irregular_recipient_actions_preserve_all_three_arguments() {
        for (base, past) in [
            ("send", "sent"),
            ("give", "gave"),
            ("lend", "lent"),
            ("bring", "brought"),
            ("sell", "sold"),
        ] {
            let claim = format!("Clara {past} the parcel to Daniel");
            let denial = format!("Clara did not {base} the parcel to Daniel");
            assert_eq!(
                atomic_irregular_action_relation(&denial, &claim),
                Some((false, true))
            );
            assert_eq!(
                atomic_irregular_action_relation(&claim, &denial),
                Some((false, false))
            );
            assert_eq!(
                atomic_irregular_action_relation(&denial, &denial),
                Some((true, true))
            );
            assert_eq!(analyze(&denial, &claim).outcome().0, "negative");
            assert_eq!(analyze(&claim, &denial).outcome().0, "negative");
            assert_eq!(
                analyze(&format!("{claim}. {denial}."), &claim).outcome().0,
                "conflicting"
            );
            for unrelated in [
                format!("Daniel did not {base} the parcel to Clara"),
                format!("Clara did not {base} the parcel to David"),
                format!("Clara did not {base} the letter to Daniel"),
                format!("Clara did not {base} the parcel to Daniel yesterday"),
                format!("If Clara did not {base} the parcel to Daniel"),
                format!("Clara did not {base} the parcel to Daniel?"),
                format!("Clara did not {base} the parcel"),
            ] {
                assert_eq!(
                    atomic_irregular_action_relation(&unrelated, &claim),
                    None,
                    "{unrelated}"
                );
            }
        }
        let negative = "Clara did not send the parcel to Daniel";
        assert_eq!(
            analyze(&format!("The lamp is on. {negative}."), negative)
                .outcome()
                .0,
            "affirmative"
        );
    }

    #[test]
    fn swapping_patient_and_recipient_does_not_establish_a_fact() {
        for (state, claim, direct, denial) in [
            (
                "Alice sent Bob to Carol.",
                "Alice sent Carol to Bob",
                "Alice sent Carol to Bob.",
                "Alice did not send Carol to Bob.",
            ),
            (
                "The dispatcher sent the courier to the manager.",
                "The dispatcher sent the manager to the courier",
                "The dispatcher sent the manager to the courier.",
                "The dispatcher did not send the manager to the courier.",
            ),
            (
                "Ana enviou o técnico para o gerente.",
                "Ana enviou o gerente para o técnico",
                "Ana enviou o gerente para o técnico.",
                "Ana não enviou o gerente para o técnico.",
            ),
        ] {
            let result = analyze(state, claim);
            assert_eq!(
                result.outcome().0,
                "insufficient",
                "{state} / {claim}: {result:?}"
            );
            assert!(result.supporting.is_empty() && result.contradicting.is_empty());
            assert_eq!(analyze(direct, claim).outcome().0, "affirmative");
            assert_eq!(
                analyze(&format!("{state} {direct}"), claim).outcome().0,
                "affirmative"
            );
            assert_eq!(
                analyze(&format!("{state} {denial}"), claim).outcome().0,
                "negative"
            );
            assert_eq!(
                analyze(&format!("{state} {direct} {denial}"), claim)
                    .outcome()
                    .0,
                "conflicting"
            );
        }
    }

    #[test]
    fn inspection_and_repair_roles_cannot_be_reversed() {
        for (state, claim) in [
            (
                "The nurse inspected the technician.",
                "The technician inspected the nurse",
            ),
            (
                "The technician was inspected by the nurse.",
                "The nurse was inspected by the technician",
            ),
            (
                "The mechanic repaired the robot.",
                "The robot repaired the mechanic",
            ),
            (
                "O técnico inspecionou o operador.",
                "O operador inspecionou o técnico",
            ),
            ("O robô reparou o técnico.", "O técnico reparou o robô"),
        ] {
            let result = analyze(state, claim);
            assert_eq!(
                result.outcome().0,
                "insufficient",
                "{state} / {claim}: {result:?}"
            );
            assert!(result.supporting.is_empty() && result.contradicting.is_empty());
        }
        for (state, claim) in [
            (
                "The nurse inspected the technician.",
                "The nurse inspected the technician",
            ),
            (
                "The technician was inspected by the nurse.",
                "The nurse inspected the technician",
            ),
            (
                "O técnico inspecionou o operador.",
                "O técnico inspecionou o operador",
            ),
        ] {
            assert_eq!(
                analyze(state, claim).outcome().0,
                "affirmative",
                "{state} / {claim}"
            );
        }
    }

    #[test]
    fn reversed_roles_are_not_supporting_citations() {
        for (state, claim) in [
            ("Alice paid Bob.", "Bob paid Alice"),
            ("Bob was paid by Alice.", "Alice was paid by Bob"),
            ("Ana transferiu para Carlos.", "Carlos transferiu para Ana"),
            ("Alice paid Bob.", "Bob did not pay Alice"),
        ] {
            let result = analyze(state, claim);
            assert_eq!(result.outcome().0, "insufficient", "{state}: {result:?}");
        }
        let result = analyze("Alice paid Bob. Bob paid Alice.", "Bob paid Alice");
        assert_eq!(result.outcome().0, "affirmative", "{result:?}");
        assert_eq!(result.supporting.len(), 1);
        let result = analyze("Bob was paid by Alice.", "Alice paid Bob");
        assert_eq!(result.outcome().0, "affirmative", "{result:?}");
    }

    #[test]
    fn explicit_future_projection_is_not_current_evidence() {
        for (state, claim) in [
            ("The gate will be closed tomorrow.", "The gate is closed"),
            ("O portão estará fechado amanhã.", "O portão está fechado"),
            (
                "The gate is open today. The gate will be closed tomorrow.",
                "The gate is open",
            ),
        ] {
            let expected = if state.contains("today") {
                "affirmative"
            } else {
                "insufficient"
            };
            let result = analyze(state, claim);
            assert_eq!(result.outcome().0, expected, "{state}: {result:?}");
        }
    }

    #[test]
    fn interrogative_evidence_never_establishes_a_fact() {
        for (state, claim) in [
            ("Is the card locked?", "The card is locked"),
            ("Is the card not locked?", "The card is locked"),
            ("O cartão está bloqueado?", "O cartão está bloqueado"),
            (
                "The auditor asked whether two settled authorizations appear for merchant reference M-1.",
                "Two settled authorizations appear for merchant reference M-1",
            ),
            (
                "O auditor perguntou se duas autorizações foram liquidadas.",
                "Duas autorizações foram liquidadas",
            ),
            (
                "Is the card locked but is the account active?",
                "The card is locked",
            ),
            (
                "The technician asks whether the pump is operational and the valve is closed.",
                "The valve is closed",
            ),
            (
                "A engenheira perguntou ao operador se a bomba está ligada e a válvula está fechada.",
                "A válvula está fechada",
            ),
            (
                "The technician asked what the pressure is.",
                "The pressure is normal",
            ),
        ] {
            let result = analyze(state, claim);
            assert_eq!(result.outcome().0, "insufficient", "{state}: {result:?}");
            assert!(result.supporting.is_empty() && result.contradicting.is_empty());
        }
        let result = analyze(
            "The card is locked. Actually, is the card not locked?",
            "The card is locked",
        );
        assert_eq!(result.outcome().0, "affirmative", "{result:?}");
        assert_eq!(result.supporting.len(), 1);
    }

    #[test]
    fn embedded_question_detector_respects_word_boundaries_and_requests() {
        for sentence in [
            "The operator asks whether the valve is closed",
            "The operator asked them if the valve is closed",
            "The operator asked the technician whether the valve is closed",
            "A engenheira perguntou ao operador se a bomba está ligada",
            "A engenheira questiona como a bomba funciona",
        ] {
            assert!(has_reported_question(&canonical(sentence)), "{sentence}");
        }
        for sentence in [
            "The operator asked for the receipt",
            "The operator asked for a receipt if available",
            "The flask is sealed",
            "The task asks for a receipt",
        ] {
            assert!(!has_reported_question(&canonical(sentence)), "{sentence}");
        }
    }

    #[test]
    fn separate_assertion_before_embedded_question_keeps_only_factual_prefix() {
        for (state, fact, questioned) in [
            (
                "The terminal is active, and the operator asked whether the card is locked.",
                "The terminal is active",
                "The card is locked",
            ),
            (
                "A licença está válida, mas a fiscal perguntou se o cartão está bloqueado.",
                "A licença está válida",
                "O cartão está bloqueado",
            ),
        ] {
            assert_eq!(
                binary_assertion_then_question(state).map(|p| p.0),
                Some(fact)
            );
            assert_eq!(analyze(state, fact).outcome().0, "affirmative", "{state}");
            assert_eq!(
                analyze(state, questioned).outcome().0,
                "insufficient",
                "{state}"
            );
        }
        for text in [
            "The operator asked whether the terminal is active, and the card is locked",
            "If the terminal is active, and the operator asked whether the card is locked",
            "The operator says the terminal is active, and the manager asked whether the card is locked",
            "\"The terminal is active, and the operator asked whether the card is locked\"",
            "The terminal is active, or the operator asked whether the card is locked",
            "The terminal is active, and the operator asked for a receipt",
            "The terminal is active, and the operator asked whether the card is locked?",
        ] {
            assert!(binary_assertion_then_question(text).is_none(), "{text}");
        }
        use crate::quantity::SymbolicOptionProof;
        let options = ["The terminal is active", "The terminal is inactive"];
        assert_eq!(atomic_binary_state_options(&["The terminal is active, and the operator asked whether the terminal is inactive."], &options), SymbolicOptionProof::Unique(0));
        assert_eq!(atomic_binary_state_options(&["The terminal is active, and the operator asked whether the terminal is inactive.", "The terminal is inactive"], &options), SymbolicOptionProof::Unresolved);
    }

    #[test]
    fn prefix_only_question_proof_cannot_discard_later_assertions() {
        let options = ["The terminal is active", "The terminal is inactive"];
        for record in [
            "The terminal is active, and the operator asked whether the card is locked. The terminal is inactive.",
            "The terminal is active, and the operator asked whether the card is locked, but the terminal is inactive.",
            "The terminal is active, and the operator asked whether the card is locked but the terminal is inactive.",
            "The terminal is active, and the operator asked whether the card is locked\nThe terminal is inactive.",
            "The terminal is active, and the operator asked whether the card is locked -> The terminal is inactive.",
        ] {
            assert!(binary_assertion_then_question(record).is_none(), "{record}");
            assert_eq!(atomic_binary_state_options(&[record], &options), crate::quantity::SymbolicOptionProof::Unresolved, "{record}");
        }
        let options_pt = ["O terminal está ativo", "O terminal está inativo"];
        for record in [
            "O terminal está ativo, e a técnica perguntou se o cartão está bloqueado. O terminal está inativo.",
            "O terminal está ativo, e a técnica perguntou se o cartão está bloqueado, mas o terminal está inativo.",
        ] {
            assert!(binary_assertion_then_question(record).is_none(), "{record}");
            assert_eq!(atomic_binary_state_options(&[record], &options_pt), crate::quantity::SymbolicOptionProof::Unresolved, "{record}");
        }
    }

    #[test]
    fn different_sources_disagreeing_is_conflicting_evidence() {
        let evidence = analyze(PARCEL, "was the address wrong?");
        assert_eq!(evidence.conflict, ConflictKind::SourceDisagreement);
        assert!(evidence.sufficient);
        assert_eq!(evidence.supporting.len(), 1, "{evidence:?}");
        assert_eq!(evidence.contradicting.len(), 1, "{evidence:?}");
        assert_eq!(evidence.outcome().0, "conflicting");
    }

    #[test]
    fn negation_scopes_the_predicate() {
        let evidence = analyze(PARCEL, "was the parcel delivered?");
        assert_eq!(evidence.outcome().0, "negative", "{evidence:?}");
        assert!(evidence.contradicting[0].negations >= 1);
    }

    #[test]
    fn partially_matched_reports_do_not_establish_missing_actions() {
        for (state, claim) in [
            (
                "The regional committee confirms annual equipment inspections.",
                "The regional committee cancels annual equipment inspections",
            ),
            (
                "The technical director reports quarterly safety reviews.",
                "The technical director suspends quarterly safety reviews",
            ),
            (
                "A diretoria regional confirma auditorias técnicas anuais.",
                "A diretoria regional cancela auditorias técnicas anuais",
            ),
            (
                "O supervisor técnico informa revisões mensais obrigatórias.",
                "O supervisor técnico suspende revisões mensais obrigatórias",
            ),
        ] {
            let result = analyze(state, claim);
            assert_eq!(
                result.outcome().0,
                "insufficient",
                "{state} / {claim}: {result:?}"
            );
            assert!(result.supporting.is_empty() && result.contradicting.is_empty());
        }
        for (state, claim, expected) in [
            (
                "The regional committee confirms annual equipment inspections.",
                "The regional committee confirms annual equipment inspections",
                "affirmative",
            ),
            (
                "The inspector reports that the equipment is not available.",
                "The equipment is available",
                "negative",
            ),
            (
                "A diretoria regional confirma auditorias técnicas anuais.",
                "A diretoria regional confirma auditorias técnicas anuais",
                "affirmative",
            ),
            (
                "O supervisor informa que o equipamento não está disponível.",
                "O equipamento está disponível",
                "negative",
            ),
        ] {
            let result = analyze(state, claim);
            assert_eq!(
                result.outcome().0,
                expected,
                "{state} / {claim}: {result:?}"
            );
        }
    }

    #[test]
    fn unmarked_partial_facts_do_not_establish_missing_predicates_or_qualifiers() {
        for (state, claim) in [
            (
                "The maintenance team schedules annual turbine inspections.",
                "The maintenance team cancels annual turbine inspections",
            ),
            (
                "A equipe técnica agenda verificações mensais obrigatórias.",
                "A equipe técnica suspende verificações mensais obrigatórias",
            ),
            (
                "The operator inspected the safety valve.",
                "The operator repaired the safety valve",
            ),
            (
                "O operador inspecionou a válvula principal.",
                "O operador substituiu a válvula principal",
            ),
            (
                "The supervisor approved the maintenance request.",
                "The supervisor approved the emergency maintenance request",
            ),
        ] {
            let result = analyze(state, claim);
            assert_eq!(
                result.outcome().0,
                "insufficient",
                "{state} / {claim}: {result:?}"
            );
            assert!(result.supporting.is_empty() && result.contradicting.is_empty());
        }
        for (state, claim, expected) in [
            (
                "The maintenance team cancels annual turbine inspections.",
                "The maintenance team cancels annual turbine inspections",
                "affirmative",
            ),
            (
                "A equipe técnica suspende verificações mensais obrigatórias.",
                "A equipe técnica suspende verificações mensais obrigatórias",
                "affirmative",
            ),
            (
                "The operator did not repair the safety valve.",
                "The operator repaired the safety valve",
                "negative",
            ),
            (
                "O operador não substituiu a válvula principal.",
                "O operador substituiu a válvula principal",
                "negative",
            ),
        ] {
            let result = analyze(state, claim);
            assert_eq!(
                result.outcome().0,
                expected,
                "{state} / {claim}: {result:?}"
            );
        }
    }

    #[test]
    fn unrelated_propositions_are_unknown() {
        let evidence = analyze(PARCEL, "did the customer pay for express shipping?");
        assert!(!evidence.sufficient, "{evidence:?}");
        assert_eq!(evidence.outcome().0, "insufficient");
    }

    #[test]
    fn a_later_correction_resolves_instead_of_conflicting() {
        let state = "The address was wrong. Actually, the address is correct.";
        let evidence = analyze(state, "was the address wrong?");
        assert_eq!(evidence.conflict, ConflictKind::Correction, "{evidence:?}");
        assert_eq!(evidence.resolved, Some(false), "{evidence:?}");
        assert_eq!(evidence.outcome().0, "negative");
    }

    #[test]
    fn unrelated_or_wrong_entity_correction_cannot_erase_factual_evidence() {
        let claim = "The container A17 was securely sealed by the technician";
        for state in [
            "The container A17 was securely sealed by the technician. Actually, the delivery schedule changed.",
            "The container A17 was securely sealed by the technician. Actually, the container B29 was not securely sealed by the technician.",
        ] {
            let evidence = analyze(state, claim);
            assert_eq!(evidence.outcome().0, "affirmative", "{evidence:?}");
            assert_eq!(evidence.supporting.len(), 1);
            assert!(evidence.contradicting.is_empty());
        }
    }

    #[test]
    fn pronoun_state_requires_an_actual_antecedent() {
        for (state, claim, expected) in [
            ("It is locked.", "The card is locked", "insufficient"),
            (
                "The card is active. The account is active. It is locked.",
                "The card is locked",
                "insufficient",
            ),
            (
                "The card is active. The account is active. It is locked.",
                "The account is locked",
                "insufficient",
            ),
            (
                "The account is active. It is locked.",
                "The account is locked",
                "affirmative",
            ),
            (
                "Is the card active? It is locked.",
                "The card is locked",
                "insufficient",
            ),
            (
                "The card is active. It is not locked.",
                "The card is locked",
                "negative",
            ),
            (
                "The card is active. It is locked.",
                "The card is locked",
                "affirmative",
            ),
            (
                "O cartão está ativo. A conta está ativa. Ela está bloqueada.",
                "O cartão está bloqueado",
                "insufficient",
            ),
            (
                "A conta está ativa. Ela está fechada.",
                "A conta está fechada",
                "affirmative",
            ),
        ] {
            let result = analyze(state, claim);
            assert_eq!(
                result.outcome().0,
                expected,
                "{state} / {claim}: {result:?}"
            );
        }
    }

    #[test]
    fn explicit_state_time_queries_do_not_import_other_periods() {
        for (state, claim, expected) in [
            (
                "The card was locked yesterday.",
                "The card is locked now",
                "insufficient",
            ),
            (
                "The card was locked last week.",
                "The card was locked yesterday",
                "insufficient",
            ),
            (
                "The card was locked yesterday. The card is not locked today.",
                "The card was locked yesterday",
                "affirmative",
            ),
            (
                "The card is not locked today. The card was locked yesterday.",
                "The card is locked today",
                "negative",
            ),
            (
                "O cartão estava bloqueado ontem.",
                "O cartão está bloqueado hoje",
                "insufficient",
            ),
            (
                "The card is locked.",
                "The card is locked now",
                "affirmative",
            ),
        ] {
            let result = analyze(state, claim);
            assert_eq!(
                result.outcome().0,
                expected,
                "{state} / {claim}: {result:?}"
            );
            if expected == "insufficient" {
                assert!(result.supporting.is_empty() && result.contradicting.is_empty());
            }
        }
    }

    #[test]
    fn a_changed_state_is_resolved_by_temporal_scope() {
        let state = "The parcel was not delivered yesterday. It was delivered today.";
        let evidence = analyze(state, "was the parcel delivered?");
        assert_eq!(
            evidence.conflict,
            ConflictKind::TemporalChange,
            "{evidence:?}"
        );
        assert_eq!(evidence.resolved, Some(true), "{evidence:?}");
    }

    #[test]
    fn negated_temporal_proposition_inverts_resolved_truth_and_clause_roles() {
        let state = "The parcel was not delivered yesterday. It was delivered today.";
        let evidence = analyze(state, "Was the parcel not delivered?");
        assert_eq!(evidence.conflict, ConflictKind::TemporalChange);
        assert_eq!(evidence.resolved, Some(false));
        assert_eq!(evidence.outcome().0, "negative");
        assert!(evidence
            .supporting
            .iter()
            .any(|item| item.clause.contains("yesterday")));
        assert!(evidence
            .contradicting
            .iter()
            .any(|item| item.clause.contains("today")));
    }

    #[test]
    fn negation_of_unmatched_action_does_not_refute_another_action() {
        for (state, claim) in [
            (
                "The operator did not inspect the safety valve.",
                "The operator repaired the safety valve",
            ),
            (
                "The engineer did not photograph the damaged panel.",
                "The engineer replaced the damaged panel",
            ),
            (
                "O operador não inspecionou a válvula principal.",
                "O operador substituiu a válvula principal",
            ),
            (
                "A equipe não fotografou o painel danificado.",
                "A equipe reparou o painel danificado",
            ),
        ] {
            let evidence = analyze(state, claim);
            assert_eq!(
                evidence.outcome().0,
                "insufficient",
                "{state} / {claim}: {evidence:?}"
            );
        }
    }

    #[test]
    fn lexical_prefix_is_not_evidence_of_a_different_entity() {
        for (state, claim) in [
            ("The portal was inspected.", "The port was inspected"),
            ("The cabinet was repaired.", "The cabin was repaired"),
            ("O técnico removeu o cartaz.", "O técnico removeu a carta"),
            (
                "O fiscal não inspecionou o cartaz.",
                "O fiscal inspecionou a carta",
            ),
        ] {
            let evidence = analyze(state, claim);
            assert_eq!(
                evidence.outcome().0,
                "insufficient",
                "{state} / {claim}: {evidence:?}"
            );
        }
        for (state, claim, expected) in [
            (
                "The operator inspected the valve.",
                "Did the operator inspect the valve?",
                "affirmative",
            ),
            (
                "The technician did not inspect the valve.",
                "The technician inspected the valve",
                "negative",
            ),
        ] {
            let evidence = analyze(state, claim);
            assert_eq!(
                evidence.outcome().0,
                expected,
                "{state} / {claim}: {evidence:?}"
            );
        }
    }

    #[test]
    fn a_different_entity_cannot_create_a_contradiction() {
        let state = "The card was blocked. The account was not blocked.";
        let evidence = analyze(state, "was the card blocked?");
        assert!(evidence.contradicting.is_empty(), "{evidence:?}");
        assert_eq!(evidence.outcome().0, "affirmative");
    }

    #[test]
    fn explicit_entity_ids_gate_factual_attribution_even_at_high_coverage() {
        let claim = "The container A17 was securely sealed by the technician";
        for state in [
            "The container B29 was securely sealed by the technician.",
            "The container B29 was not securely sealed by the technician.",
        ] {
            let ev = analyze(state, claim);
            assert_eq!(ev.outcome().0, "insufficient", "{ev:?}");
            assert!(ev.supporting.is_empty() && ev.contradicting.is_empty());
        }
        let ev = analyze("The container B29 was not securely sealed by the technician. The container A17 was securely sealed by the technician.", claim);
        assert_eq!(ev.outcome().0, "affirmative", "{ev:?}");
        assert_eq!(ev.supporting.len(), 1);
        assert!(ev.contradicting.is_empty());
        let ev = analyze(
            "A caixa B29 foi lacrada pelo técnico responsável.",
            "A caixa A17 foi lacrada pelo técnico responsável",
        );
        assert_eq!(ev.outcome().0, "insufficient", "{ev:?}");
    }

    #[test]
    fn uncertain_verification_and_rumors_cannot_settle_observations() {
        for (state, claim) in [
            ("Unconfirmed: the card is locked.", "The card is locked"),
            ("Unverified: the card is not locked.", "The card is locked"),
            ("Rumor: the card is locked.", "The card is locked"),
            ("Boato: o cartão está bloqueado.", "O cartão está bloqueado"),
            ("The card is supposedly locked.", "The card is locked"),
        ] {
            let result = analyze(state, claim);
            assert_eq!(result.outcome().0, "insufficient", "{state}: {result:?}");
            assert!(result.supporting.is_empty() && result.contradicting.is_empty());
        }
        assert_eq!(
            analyze(
                "The draft invoice is approved.",
                "The draft invoice is approved"
            )
            .outcome()
            .0,
            "affirmative"
        );
    }

    #[test]
    fn c108_epistemic_negation_is_not_a_fact() {
        for (state, claim) in [
            (
                "The generator may not be operational.",
                "The generator is operational",
            ),
            ("The badge might be valid.", "The badge is valid"),
            ("The seal could be damaged.", "The seal is damaged"),
            (
                "The manifest is probably incomplete.",
                "The manifest is incomplete",
            ),
            (
                "A bateria pode nao estar carregada.",
                "A bateria esta carregada",
            ),
            ("Talvez a bomba esteja ativa.", "A bomba esta ativa"),
            (
                "O portao nao foi confirmado como fechado.",
                "O portao esta fechado",
            ),
        ] {
            for ev in [analyze(state, claim), analyze_criterion(state, claim)] {
                assert_eq!(ev.outcome().0, "insufficient", "{state}: {ev:?}");
                assert!(ev.supporting.is_empty() && ev.contradicting.is_empty());
                assert!(ev.neutral.iter().any(|i| i.modality == "hypothetical"));
            }
        }
    }

    #[test]
    fn c108_uncertain_correction_does_not_erase_fact() {
        let claim = "The generator is operational";
        let state =
            "The generator is operational. Actually the generator might not be operational.";
        for result in [analyze(state, claim), analyze_criterion(state, claim)] {
            assert_eq!(result.outcome().0, "affirmative", "{result:?}");
            assert!(result.contradicting.is_empty());
        }
        assert_eq!(
            analyze(
                "The generator is operational. The generator is not operational.",
                claim
            )
            .outcome()
            .0,
            "conflicting"
        );
    }

    #[test]
    fn c108_calendar_and_normative_controls() {
        for (state, claim) in [
            (
                "The badge was activated on May 12.",
                "The badge was activated",
            ),
            (
                "The Mayfield badge is valid.",
                "The Mayfield badge is valid",
            ),
            (
                "The operator must isolate the device if it is compromised.",
                "The operator must isolate the device if it is compromised.",
            ),
        ] {
            assert_eq!(analyze(state, claim).outcome().0, "affirmative", "{state}");
        }
    }

    #[test]
    fn hypothetical_clauses_are_not_evidence() {
        let state = "If the parcel does not arrive by friday the customer will ask for a refund.";
        let evidence = analyze(state, "did the parcel arrive?");
        assert_eq!(evidence.outcome().0, "insufficient", "{evidence:?}");
    }

    #[test]
    fn normative_antecedents_do_not_establish_observed_facts() {
        for (state, claim) in [
            (
                "Policy requires a manual review when the certificate is expired.",
                "The certificate is expired",
            ),
            (
                "The operator must isolate the device if it is compromised.",
                "The device is compromised",
            ),
            (
                "A norma exige revisão quando o equipamento está avariado.",
                "O equipamento está avariado",
            ),
        ] {
            let result = analyze(state, claim);
            assert_eq!(result.outcome().0, "insufficient", "{result:?}");
        }
        assert_eq!(
            analyze(
                "The certificate expired when the system was offline.",
                "The certificate expired"
            )
            .outcome()
            .0,
            "affirmative"
        );
        assert_eq!(analyze("Policy requires review when the certificate is expired. The certificate is active.", "The certificate is active").outcome().0, "affirmative");
        let rule = "Policy requires review when the certificate is expired.";
        assert_eq!(analyze(rule, rule).outcome().0, "affirmative");
    }

    #[test]
    fn compatible_extra_clauses_do_not_conflict() {
        let state = "The refund was issued but the customer has not received it.";
        let evidence = analyze(state, "was the refund issued?");
        assert!(evidence.contradicting.is_empty(), "{evidence:?}");
        assert_eq!(evidence.outcome().0, "affirmative");
    }

    #[test]
    fn coordinated_negative_predicate_binds_only_same_sentence_subject() {
        let state = "Operator 17 inspected the console but did not approve the update.";
        let claim = "Operator 17 approved the update";
        let evidence = analyze(state, claim);
        assert_eq!(evidence.outcome().0, "negative", "{evidence:?}");
        assert_eq!(
            evidence.contradicting[0].clause,
            "but did not approve the update"
        );
        assert!(state.contains(&evidence.contradicting[0].clause));
        for unbound in [
            "Operator 17 inspected the console. But did not approve the update.",
            "Operator 17 inspected the console but Operator 18 did not approve the update.",
            "If Operator 17 inspected the console but did not approve the update.",
        ] {
            assert!(
                split_clauses(unbound)
                    .iter()
                    .all(|(_, subject)| subject.is_none()),
                "{unbound}"
            );
        }
        assert_eq!(
            inherited_subject("O operador estava presente", "mas nao foi autorizado").as_deref(),
            Some("O operador")
        );
    }

    #[test]
    fn c109_binary_state_composes_lexical_and_explicit_negation() {
        for (claim, opposite) in [
            ("The console is online", "The console remains offline"),
            ("The account is enabled", "The account is disabled"),
            ("The field is included", "The field is excluded"),
            ("O recurso esta ativo", "O recurso permanece inativo"),
        ] {
            for relation in [analyze(opposite, claim), analyze_criterion(opposite, claim)] {
                assert_eq!(relation.outcome().0, "negative", "{relation:?}");
                assert_eq!(relation.coverage, 1.0);
            }
            let both = format!("{claim}. {opposite}.");
            assert_eq!(analyze(&both, claim).outcome().0, "conflicting");
        }
        assert_eq!(
            analyze("The console is not offline", "The console is online")
                .outcome()
                .0,
            "affirmative"
        );
        assert_eq!(
            analyze("The console is offline", "The console is not online")
                .outcome()
                .0,
            "affirmative"
        );
        assert_eq!(
            analyze("The console is not offline", "The console is not online")
                .outcome()
                .0,
            "negative"
        );
    }

    #[test]
    fn c109_binary_state_requires_identical_subject_and_assertion() {
        for state in [
            "The remote console is offline",
            "The backup console is offline",
            "The consoles are offline",
            "The console might be offline",
            "The console is probably offline",
        ] {
            let result = analyze(state, "The console is online");
            assert!(
                result.supporting.is_empty() && result.contradicting.is_empty(),
                "{state}: {result:?}"
            );
        }
        assert_eq!(
            analyze("The console is online", "The console is online")
                .outcome()
                .0,
            "affirmative"
        );
        assert_eq!(
            analyze("The console is offline", "The console is offline")
                .outcome()
                .0,
            "affirmative"
        );
    }

    #[test]
    fn c110_portuguese_preverbal_negation_composes_without_scope_leakage() {
        for (yes, no, opposite, negated_opposite, other) in [
            (
                "O acesso esta ativo",
                "O acesso nao esta ativo",
                "O acesso permanece inativo",
                "O acesso nao permanece inativo",
                "O acesso reserva nao esta ativo",
            ),
            (
                "A porta esta aberta",
                "A porta nao esta aberta",
                "A porta permanece fechada",
                "A porta nao permanece fechada",
                "A porta lateral nao esta aberta",
            ),
            (
                "Os registros estao incluidos",
                "Os registros nao estao incluidos",
                "Os registros permanecem excluidos",
                "Os registros nao permanecem excluidos",
                "Os registros externos nao estao incluidos",
            ),
        ] {
            for evaluate in [analyze as fn(&str, &str) -> NoulEvidence, analyze_criterion] {
                assert_eq!(evaluate(no, yes).outcome().0, "negative");
                assert_eq!(evaluate(opposite, no).outcome().0, "affirmative");
                assert_eq!(evaluate(negated_opposite, yes).outcome().0, "affirmative");
                assert_eq!(evaluate(negated_opposite, no).outcome().0, "negative");
                assert_eq!(evaluate(other, yes).outcome().0, "insufficient");
                assert_eq!(evaluate(other, no).outcome().0, "insufficient");
            }
        }
    }

    #[test]
    fn c110_closed_inventory_is_unambiguous_and_all_polarities_compose() {
        let mut vocabulary = BTreeSet::new();
        for (i, &(positive, negative)) in BINARY_STATES.iter().enumerate() {
            assert!(vocabulary.insert(positive));
            assert!(vocabulary.insert(negative));
            // All surface pairs are explicit; no automatic suffix inversion.
            let portuguese = i >= 9;
            let assertion = |predicate: &str, negate: bool| {
                if matches!(
                    predicate,
                    "ligado"
                        | "desligado"
                        | "ligada"
                        | "desligada"
                        | "ligados"
                        | "desligados"
                        | "ligadas"
                        | "desligadas"
                ) {
                    let (subject, verb) = match predicate {
                        "ligado" | "desligado" => ("O motor", "esta"),
                        "ligada" | "desligada" => ("A maquina", "esta"),
                        "ligados" | "desligados" => ("Os motores", "estao"),
                        _ => ("As maquinas", "estao"),
                    };
                    format!(
                        "{subject} {}{verb} {predicate}",
                        if negate { "nao " } else { "" }
                    )
                } else if portuguese {
                    format!(
                        "O recurso {}esta {predicate}",
                        if negate { "nao " } else { "" }
                    )
                } else {
                    format!(
                        "The resource is {}{predicate}",
                        if negate { "not " } else { "" }
                    )
                }
            };
            for (p, p_truth) in [(positive, true), (negative, false)] {
                for (q, q_truth) in [(positive, true), (negative, false)] {
                    for p_neg in [false, true] {
                        for q_neg in [false, true] {
                            let state = assertion(p, p_neg);
                            let claim = assertion(q, q_neg);
                            let expected = if (p_truth ^ p_neg) == (q_truth ^ q_neg) {
                                "affirmative"
                            } else {
                                "negative"
                            };
                            let result = analyze(&state, &claim);
                            assert_eq!(result.outcome().0, expected, "{state} / {claim}");
                            assert_eq!(result.coverage, 1.0);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn portuguese_power_states_require_equipment_and_agreement() {
        use crate::quantity::SymbolicOptionProof::*;
        for (on, off) in [
            ("O motor 42 está ligado", "O motor 42 está desligado"),
            ("A bomba está ligada", "A bomba está desligada"),
            ("Os sensores estão ligados", "Os sensores estão desligados"),
            ("As lâmpadas estão ligadas", "As lâmpadas estão desligadas"),
        ] {
            assert_eq!(atomic_binary_state_relation(on, off), Some(false));
            assert_eq!(atomic_binary_state_options(&[on], &[off, on]), Unique(1));
            assert_eq!(atomic_binary_state_options(&[off], &[off, on]), Unique(0));
            assert_eq!(
                atomic_binary_state_options(&[on, off], &[off, on]),
                Unresolved
            );
            assert_eq!(analyze(on, off).outcome().0, "negative");
        }
        let options = ["O motor 42 está desligado", "O motor 42 está ligado"];
        assert_eq!(
            atomic_binary_state_options(&["O motor 43 está desligado", options[1]], &options),
            Unique(1)
        );
        for text in [
            "O motor 42 está ligado?",
            "O motor 42 estava ligado",
            "O motor 042 está ligado",
            "O motor 42 está ligada",
            "O motor 42 está ligado à rede",
            "O motor 42 está ligado e o motor 42 está desligado",
        ] {
            assert_eq!(
                atomic_binary_state_options(&[text], &options),
                Unresolved,
                "{text}"
            );
        }
        for (on, off) in [
            ("O cliente está ligado", "O cliente está desligado"),
            ("O contrato está ligado", "O contrato está desligado"),
            ("A pessoa está ligada", "A pessoa está desligada"),
            ("Os motores está ligados", "Os motores está desligados"),
            ("O motor está ligada", "O motor está desligada"),
        ] {
            assert_eq!(atomic_binary_state_relation(on, off), None);
            assert_eq!(
                atomic_binary_state_options(&[on], &[off, on]),
                NotApplicable
            );
        }
    }

    #[test]
    fn double_negation_denies_the_proposition() {
        let state = "Nothing was refunded and the charge was not reversed either.";
        let evidence = analyze(state, "was the charge reversed?");
        assert_eq!(evidence.outcome().0, "negative", "{evidence:?}");
    }

    #[test]
    fn portuguese_contradiction_is_detected() {
        let state = "A transportadora afirma que o endereco estava errado; o cliente confirma que o endereco esta correto.";
        let evidence = analyze(state, "o endereco estava errado?");
        assert_eq!(
            evidence.conflict,
            ConflictKind::SourceDisagreement,
            "{evidence:?}"
        );
        assert_eq!(evidence.outcome().0, "conflicting");
    }

    #[test]
    fn additive_focus_and_portuguese_prepositions_are_not_negations() {
        for (state, claim, expected) in [
            (
                "O pagamento no sistema foi registrado.",
                "O pagamento foi registrado",
                "affirmative",
            ),
            (
                "O pagamento foi registrado no sistema.",
                "O pagamento foi registrado no sistema",
                "affirmative",
            ),
            (
                "O pagamento foi registrado no sistema.",
                "O pagamento foi registrado",
                "affirmative",
            ),
            (
                "O pagamento não foi registrado no sistema.",
                "O pagamento foi registrado no sistema",
                "negative",
            ),
            (
                "The payment was not only recorded but also verified.",
                "The payment was recorded",
                "affirmative",
            ),
            (
                "The payment was recorded.",
                "The payment was not only recorded but also verified",
                "insufficient",
            ),
            (
                "No payment was recorded.",
                "The payment was recorded",
                "negative",
            ),
        ] {
            let result = analyze(state, claim);
            assert_eq!(
                result.outcome().0,
                expected,
                "{state} / {claim}: {result:?}"
            );
        }
    }

    #[test]
    fn emphatic_negation_does_not_consume_quantifier_phrases() {
        assert!(emphatic_negation_spans(&tokens_of("not at all locations")).is_empty());
        assert_eq!(
            emphatic_negation_spans(&tokens_of("not at all recorded")),
            vec![0..3]
        );
        assert_eq!(
            emphatic_negation_spans(&tokens_of("not at all active")),
            vec![0..3]
        );
    }

    #[test]
    fn independent_formula_verifier_matches_exhaustive_models() {
        let scopes: Vec<BinaryScope> = (0..3).map(|i| (vec![format!("v{i}")], 0)).collect();
        for mask in 0..256usize {
            let premises: Vec<_> = (0..8usize)
                .filter(|i| mask & (1 << i) != 0)
                .map(|signs| {
                    GroupedBinaryFormula::Flat(
                        false,
                        scopes
                            .iter()
                            .enumerate()
                            .map(|(i, scope)| BinaryLiteral {
                                scope: scope.clone(),
                                value: signs & (1 << i) != 0,
                            })
                            .collect(),
                    )
                })
                .collect();
            for (index, scope) in scopes.iter().enumerate() {
                for value in [false, true] {
                    let query = GroupedBinaryFormula::Atom(BinaryLiteral {
                        scope: scope.clone(),
                        value,
                    });
                    let mut expected = 0;
                    for model in 0..8usize {
                        if (0..8usize)
                            .filter(|i| mask & (1 << i) != 0)
                            .all(|i| model != (i ^ 7))
                        {
                            expected |= if (model & (1 << index) != 0) == value {
                                2
                            } else {
                                1
                            };
                        }
                    }
                    assert_eq!(
                        enumerate_binary_models(
                            &premises,
                            &query,
                            &scopes,
                            &mut BTreeMap::new(),
                            &mut 32768
                        ),
                        Some(expected),
                        "mask={mask}, index={index}, value={value}"
                    );
                }
            }
        }
        let atom = GroupedBinaryFormula::Atom(BinaryLiteral {
            scope: scopes[0].clone(),
            value: true,
        });
        assert_eq!(
            enumerate_binary_models(&[], &atom, &scopes, &mut BTreeMap::new(), &mut 0),
            None
        );
        assert_eq!(
            enumerate_binary_models(&[], &atom, &scopes, &mut BTreeMap::new(), &mut 1),
            None
        );
        let grouped = [
            "(The card 101 is active and valid) or (The terminal 202 is active).",
            "The terminal 202 is inactive.",
        ];
        assert!(independently_verify_binary_records(
            &grouped,
            "The card 101 is active and valid",
            true
        ));
        assert!(!independently_verify_binary_records(
            &grouped,
            "The card 101 is active and valid",
            false
        ));
        assert!(independently_verify_binary_records(
            &grouped,
            "not (The card 101 is active and valid)",
            false
        ));
        assert!(!independently_verify_binary_records(
            &grouped,
            "The card 101 is open",
            true
        ));
        assert!(!independently_verify_binary_records(
            &grouped,
            "The card 101 is open",
            false
        ));
    }

    #[test]
    fn indexed_cnf_normalization_preserves_every_two_variable_truth_table() {
        let literals = [(0, false), (0, true), (1, false), (1, true)];
        // Include duplicate literals, tautologies and the empty clause.
        let mut inventory = vec![vec![]];
        for &a in &literals {
            inventory.push(vec![a]);
            for &b in &literals {
                inventory.push(vec![a, b]);
                for &c in &literals {
                    inventory.push(vec![a, b, c]);
                }
            }
        }
        let evaluate = |clauses: &[Vec<(usize, bool)>], model: usize| {
            clauses.iter().all(|clause| {
                clause
                    .iter()
                    .any(|&(index, value)| ((model & (1 << index)) != 0) == value)
            })
        };
        for first in &inventory {
            for second in &inventory {
                let original = vec![first.clone(), second.clone()];
                let mut normalized = original.clone();
                normalize_indexed_cnf(&mut normalized);
                for model in 0..4 {
                    assert_eq!(
                        evaluate(&original, model),
                        evaluate(&normalized, model),
                        "{original:?}, model={model}"
                    );
                }
                let expected = if (0..4).any(|model| evaluate(&original, model)) {
                    SatSearch::Satisfiable
                } else {
                    SatSearch::Unsatisfiable
                };
                assert_eq!(
                    search_residual_cnf(&normalized, vec![None; 2], &mut 32),
                    expected,
                    "{original:?}"
                );
            }
        }
    }

    #[test]
    fn redundant_cnf_literals_do_not_consume_branch_budget() {
        let raw = vec![vec![(0, true), (0, false)], vec![(1, true), (1, true)]];
        assert_eq!(
            search_residual_cnf(&raw, vec![None; 2], &mut 1),
            SatSearch::BudgetExhausted
        );
        let mut normalized = raw;
        normalize_indexed_cnf(&mut normalized);
        assert_eq!(normalized, vec![vec![(1, true)]]);
        assert_eq!(
            search_residual_cnf(&normalized, vec![None; 2], &mut 1),
            SatSearch::Satisfiable
        );
        normalized.push(vec![]);
        normalize_indexed_cnf(&mut normalized);
        assert_eq!(
            search_residual_cnf(&normalized, vec![None; 2], &mut 1),
            SatSearch::Unsatisfiable
        );
    }

    #[test]
    fn symbolic_budget_exhaustion_is_not_logical_indeterminacy() {
        let records = [
            "The card 101 is active or valid.",
            "The card 101 is invalid.",
        ];
        let claim = "The card 101 is active";
        assert_eq!(
            compound_binary_records_with_budget(&records, claim, 0),
            Some(BinaryConstraintResult::BudgetExhausted)
        );
        assert_eq!(
            compound_binary_records_result(&records, claim),
            Some(BinaryConstraintResult::Entailed(true))
        );
        let ambiguous = [
            "The card 101 is active or valid.",
            "The terminal 202 is online.",
        ];
        assert_eq!(
            compound_binary_records_result(&ambiguous, claim),
            Some(BinaryConstraintResult::Undetermined)
        );
    }

    #[test]
    fn partial_binary_conflict_guard_preserves_whole_records_and_identity() {
        let fact = "The card 101 is active.";
        let alternative = "The card 101 is inactive or valid.";
        let negative = "The card 101 is invalid.";
        let noise = "The service desk handles customer requests.";
        let claim = "The card 101 is active";
        assert!(partial_binary_inconsistency(
            &[fact, alternative, negative, noise],
            claim
        ));
        assert!(partial_binary_inconsistency(
            &[noise, negative, alternative, fact],
            claim
        ));
        // The complete symbolic verifier, not this guard, handles a fully
        // parsed set. A consistent subset cannot prove the complete set.
        assert!(!partial_binary_inconsistency(
            &[fact, alternative, negative],
            claim
        ));
        assert!(!partial_binary_inconsistency(
            &[alternative, negative, noise],
            claim
        ));
        for replacement in [
            "The card 102 is invalid.",
            "The card 101 might be invalid.",
            "The card 101 was invalid yesterday.",
            "The card 101 is invalid. The service desk handles customer requests.",
            "The card is invalid.",
        ] {
            assert!(
                !partial_binary_inconsistency(&[fact, alternative, replacement, noise], claim),
                "{replacement}"
            );
        }
        assert!(!partial_binary_inconsistency(
            &[fact, alternative, negative, noise],
            "The card is active"
        ));
        let over_limit = [
            fact,
            alternative,
            negative,
            noise,
            noise,
            noise,
            noise,
            noise,
            noise,
            noise,
            noise,
        ];
        assert!(!partial_binary_inconsistency(&over_limit, claim));
    }

    #[test]
    fn compound_equivalence_preserves_truth_tables_and_expansion_bounds() {
        for (source, atoms) in [
            ("(The card 101 is active and valid) if and only if (The terminal 202 is online or open)", ["The card 101 is active", "The card 101 is valid", "The terminal 202 is online", "The terminal 202 is open"]),
            ("(O cartão 101 está ativo e válido) se e somente se (O terminal 202 está ativo ou aberto)", ["O cartão 101 está ativo", "O cartão 101 está válido", "O terminal 202 está ativo", "O terminal 202 está aberto"]),
        ] {
            let formula = grouped_binary_formula(source, 0).expect(source);
            assert_eq!(expanded_binary_tokens(&formula), 17);
            for mask in 0..16usize {
                let expected = ((mask & 3) == 3) == ((mask & 12) != 0);
                let mut assignment = BTreeMap::new();
                let mut facts = Vec::new();
                for (i, atom) in atoms.iter().enumerate() {
                    let mut literal = BinaryLiteral::from(&binary_clause(&tokens_of(atom)).unwrap());
                    literal.value = mask & (1 << i) != 0;
                    assignment.insert(literal.scope.clone(), literal.value);
                    facts.push(vec![literal]);
                }
                assert_eq!(partial_binary_value(&formula, &assignment), Some(expected));
                for negate in [false, true] {
                    let mut clauses = grouped_binary_cnf(&formula, negate).unwrap();
                    clauses.extend(facts.clone());
                    assert_eq!(search_binary_formula(&clauses, &mut 8192), if expected ^ negate { SatSearch::Satisfiable } else { SatSearch::Unsatisfiable });
                }
            }
        }
        let atom = "The card 101 is active";
        let mut nested = atom.to_string();
        let mut size = 1;
        for _ in 0..6 {
            nested = format!("({nested}) if and only if ({atom})");
            size = 2 * (size + 1) + 5;
            assert_eq!(
                expanded_binary_tokens(&grouped_binary_formula(&nested, 0).unwrap()),
                size
            );
        }
        let oversized = format!("({nested}) if and only if ({atom})");
        assert!(grouped_binary_formula(&oversized, 0).is_none());
        assert!(grouped_binary_fallback_blocked(&[&oversized], atom));
        let rule = "(The card 101 is active and valid) if and only if (The terminal 202 is online or open)";
        assert_eq!(
            compound_binary_records_result(
                &[rule, "The card 101 is active", "The card 101 is valid"],
                "The terminal 202 is online"
            ),
            Some(BinaryConstraintResult::Undetermined)
        );
        assert_eq!(
            compound_binary_records_result(
                &[rule, "The terminal 202 is online"],
                "The card 101 is valid"
            ),
            Some(BinaryConstraintResult::Entailed(true))
        );
        assert!(independently_verify_binary_records(
            &[rule, "The terminal 202 is online"],
            "The card 101 is valid",
            true
        ));
        assert_eq!(
            compound_binary_records_result(
                &[
                    rule,
                    "The card 101 is active",
                    "The card 101 is valid",
                    "The terminal 202 is offline"
                ],
                "The terminal 202 is open"
            ),
            Some(BinaryConstraintResult::Entailed(true))
        );
    }

    #[test]
    fn necessary_sufficient_and_equivalent_conditions_preserve_direction() {
        for (a, not_a, b, not_b, only_if, if_, iff) in [
            (
                "The card 101 is active",
                "The card 101 is inactive",
                "The terminal 202 is online",
                "The terminal 202 is offline",
                "only if",
                "if",
                "if and only if",
            ),
            (
                "O cartão 101 está ativo",
                "O cartão 101 está inativo",
                "O terminal 202 está válido",
                "O terminal 202 está inválido",
                "somente se",
                "se",
                "se e somente se",
            ),
        ] {
            for (connector, forward, reverse) in [
                (only_if, true, false),
                (if_, false, true),
                (iff, true, true),
            ] {
                let rule = format!("({a}) {connector} ({b})");
                for claim in [a, b, not_a, not_b] {
                    assert_eq!(
                        compound_binary_claim_result(&rule, claim),
                        Some(BinaryConstraintResult::Undetermined),
                        "{rule} / {claim}"
                    );
                }
                for (fact, claim, supported) in [
                    (a, b, forward),
                    (not_b, not_a, forward),
                    (b, a, reverse),
                    (not_a, not_b, reverse),
                ] {
                    let expected = Some(if supported {
                        BinaryConstraintResult::Entailed(true)
                    } else {
                        BinaryConstraintResult::Undetermined
                    });
                    assert_eq!(
                        compound_binary_records_result(&[&rule, fact], claim),
                        expected,
                        "{rule}: {fact} / {claim}"
                    );
                    assert_eq!(
                        compound_binary_records_result(&[fact, &rule], claim),
                        expected
                    );
                }
            }
        }
        for malformed in [
            "(The card 101 is active) only if The terminal 202 is online",
            "(The card 101 is active) only if (The terminal 202 is online) or (The terminal 202 is valid)",
            "(The card 101 is active) ) only if (The terminal 202 is online)",
            "(The card 101 is active) if and only if (The terminal 202 might be online)",
        ] {
            assert!(grouped_binary_formula(malformed, 0).is_none(), "{malformed}");
            assert!(grouped_binary_fallback_blocked(&[malformed], "The terminal 202 is online"));
        }
        let chain = [
            "(The card 101 is active) only if (The terminal 202 is online)",
            "(The device 303 is valid) if (The terminal 202 is online)",
            "(The device 303 is valid) if and only if (The account 404 is open)",
            "The card 101 is active",
        ];
        for records in [chain, [chain[3], chain[2], chain[0], chain[1]]] {
            assert_eq!(
                compound_binary_records_result(&records, "The account 404 is open"),
                Some(BinaryConstraintResult::Entailed(true))
            );
            assert!(independently_verify_binary_records(
                &records,
                "The account 404 is open",
                true
            ));
        }
    }

    #[test]
    fn explicit_grouped_conditionals_do_not_assert_either_operand() {
        for (rule, antecedent, consequent, opposite_antecedent, opposite_consequent) in [
            (
                "If (The card 101 is active) then (The terminal 202 is online)",
                "The card 101 is active",
                "The terminal 202 is online",
                "The card 101 is inactive",
                "The terminal 202 is offline",
            ),
            (
                "Se (O cartão 101 está ativo) então (O terminal 202 está válido)",
                "O cartão 101 está ativo",
                "O terminal 202 está válido",
                "O cartão 101 está inativo",
                "O terminal 202 está inválido",
            ),
        ] {
            for claim in [antecedent, consequent] {
                assert_eq!(
                    compound_binary_claim_result(rule, claim),
                    Some(BinaryConstraintResult::Undetermined),
                    "{rule}: {claim}"
                );
            }
            for (fact, claim, expected) in [
                (
                    antecedent,
                    consequent,
                    BinaryConstraintResult::Entailed(true),
                ),
                (
                    opposite_consequent,
                    opposite_antecedent,
                    BinaryConstraintResult::Entailed(true),
                ),
                (consequent, antecedent, BinaryConstraintResult::Undetermined),
                (
                    opposite_antecedent,
                    opposite_consequent,
                    BinaryConstraintResult::Undetermined,
                ),
                (
                    antecedent,
                    opposite_consequent,
                    BinaryConstraintResult::Entailed(false),
                ),
            ] {
                let expected = Some(expected);
                assert_eq!(
                    compound_binary_records_result(&[rule, fact], claim),
                    expected,
                    "{rule}: {fact} / {claim}"
                );
                assert_eq!(
                    compound_binary_records_result(&[fact, rule], claim),
                    expected
                );
            }
            assert_eq!(
                compound_binary_records_result(
                    &[rule, antecedent, opposite_consequent],
                    consequent
                ),
                Some(BinaryConstraintResult::Inconsistent)
            );
        }
        for malformed in [
            "If (The card 101 is active) then The terminal 202 is online",
            "If (The card 101 is active) then (The terminal 202 is online) or (The terminal 202 is valid)",
            "If (The card 101 is active) então (The terminal 202 is online)",
            "If (The card 101 is active) then (The terminal 202 might be online)",
            "If (The card 101 is active) then (The terminal 202 must be online)",
            "If () then (The terminal 202 is online)",
        ] {
            assert!(grouped_binary_formula(malformed, 0).is_none(), "{malformed}");
            assert!(grouped_binary_fallback_blocked(&[malformed], "The terminal 202 is online"), "{malformed}");
        }
        let rule =
            "If (The card 101 is active and valid) then (The terminal 202 is online or valid)";
        assert_eq!(
            compound_binary_records_result(
                &[
                    rule,
                    "The card 101 is active",
                    "The card 101 is valid",
                    "The terminal 202 is offline"
                ],
                "The terminal 202 is valid"
            ),
            Some(BinaryConstraintResult::Entailed(true))
        );
    }

    #[test]
    fn explicit_natural_group_negation_preserves_truth_conditions() {
        for (negated, positive, disjunction) in [
            (
                "It is not true that (The card 101 is active or valid)",
                "The card 101 is active",
                true,
            ),
            (
                "It is not true that (The card 101 is active and valid)",
                "The card 101 is active",
                false,
            ),
            (
                "Não é verdade que (O cartão 101 está ativo ou válido)",
                "O cartão 101 está ativo",
                true,
            ),
            (
                "Não é verdade que (O cartão 101 está ativo e válido)",
                "O cartão 101 está ativo",
                false,
            ),
        ] {
            assert_eq!(
                compound_binary_claim_result(negated, positive),
                Some(if disjunction {
                    BinaryConstraintResult::Entailed(false)
                } else {
                    BinaryConstraintResult::Undetermined
                }),
                "{negated}"
            );
        }
        for (records, claim, expected) in [
            (
                vec![
                    "It is not true that (The card 101 is active and valid)",
                    "The card 101 is valid",
                ],
                "The card 101 is inactive",
                BinaryConstraintResult::Entailed(true),
            ),
            (
                vec![
                    "Não é verdade que (O cartão 101 está ativo e válido)",
                    "O cartão 101 está válido",
                ],
                "O cartão 101 está inativo",
                BinaryConstraintResult::Entailed(true),
            ),
            (
                vec!["The card 101 is active", "The card 101 is valid"],
                "It is not true that (The card 101 is active and valid)",
                BinaryConstraintResult::Entailed(false),
            ),
        ] {
            let expected = Some(expected);
            assert_eq!(compound_binary_records_result(&records, claim), expected);
            let reversed: Vec<_> = records.iter().copied().rev().collect();
            assert_eq!(compound_binary_records_result(&reversed, claim), expected);
        }
        for malformed in [
            "It is not true that (The card 101 is active) or (The card 101 is valid)",
            "Não é verdade que (O cartão 101 está ativo) ou (O cartão 101 está válido)",
            "It is not true that (The card 101 is active",
            "It is not true that ()",
            "It is not true that (The card 101 might be active)",
            "The manager says it is not true that (The card 101 is active)",
        ] {
            assert!(
                grouped_binary_formula(malformed, 0).is_none(),
                "{malformed}"
            );
            assert!(
                grouped_binary_fallback_blocked(&[malformed], "The card 101 is active")
                    || !malformed.contains("active"),
                "{malformed}"
            );
        }
    }

    #[test]
    fn grouped_binary_formulas_match_truth_tables_and_reject_ambiguous_scope() {
        let formulas = [
            (
                "(The card is active and valid) or (The terminal is active)",
                0,
            ),
            (
                "The card is active and (The card is valid or the terminal is active)",
                1,
            ),
            (
                "not ((The card is active and valid) or (The terminal is active))",
                2,
            ),
            (
                "not (The card is active) or (The card is valid and the terminal is active)",
                3,
            ),
            ("not (not (The card is active and valid))", 4),
        ];
        let atoms = [
            "The card is active",
            "The card is valid",
            "The terminal is active",
        ];
        for (source, kind) in formulas {
            let formula = grouped_binary_formula(source, 0).expect(source);
            for mask in 0..8usize {
                let (a, b, c) = (mask & 1 != 0, mask & 2 != 0, mask & 4 != 0);
                let expected = match kind {
                    0 => (a && b) || c,
                    1 => a && (b || c),
                    2 => !((a && b) || c),
                    3 => !a || (b && c),
                    _ => a && b,
                };
                for negate in [false, true] {
                    let mut clauses = grouped_binary_cnf(&formula, negate).unwrap();
                    for (i, atom) in atoms.iter().enumerate() {
                        let tokens = tokens_of(atom);
                        let mut literal = BinaryLiteral::from(&binary_clause(&tokens).unwrap());
                        literal.value = mask & (1 << i) != 0;
                        clauses.push(vec![literal]);
                    }
                    let actual = search_binary_formula(&clauses, &mut 8192);
                    assert_eq!(
                        actual,
                        if expected ^ negate {
                            SatSearch::Satisfiable
                        } else {
                            SatSearch::Unsatisfiable
                        },
                        "{source}, mask={mask}, negate={negate}"
                    );
                }
            }
        }
        for malformed in [
            "(The card is active",
            "The card is active)",
            "(The card is active) and (The card is valid) or (The terminal is active)",
            "not ()",
            "(The card is active) or",
            "(The card might be active)",
            "The card is not active and valid",
        ] {
            assert!(
                grouped_binary_formula(malformed, 0).is_none(),
                "{malformed}"
            );
        }
        let deep = format!("{}The card is active{}", "(".repeat(14), ")".repeat(14));
        assert!(grouped_binary_formula(&deep, 0).is_none());
        let wide = GroupedBinaryFormula::Group(
            false,
            (0..9)
                .map(|_| grouped_binary_formula("The card is active and valid", 0).unwrap())
                .collect(),
        );
        assert!(grouped_binary_cnf(&wide, false).is_none());
    }

    #[test]
    fn compound_binary_formula_complements_match_truth_tables() {
        let scopes: Vec<BinaryScope> = (0..3).map(|i| (vec![format!("v{i}")], 0)).collect();
        for signs in 0..8usize {
            let literals: Vec<_> = scopes
                .iter()
                .enumerate()
                .map(|(i, scope)| BinaryLiteral {
                    scope: scope.clone(),
                    value: signs & (1 << i) != 0,
                })
                .collect();
            for conjunction in [false, true] {
                for negate in [false, true] {
                    for assignment in 0..8usize {
                        let mut clauses: Vec<_> = scopes
                            .iter()
                            .enumerate()
                            .map(|(i, scope)| {
                                vec![BinaryLiteral {
                                    scope: scope.clone(),
                                    value: assignment & (1 << i) != 0,
                                }]
                            })
                            .collect();
                        append_binary_formula(&mut clauses, conjunction, &literals, negate);
                        let matches = (0..3).map(|i| (signs & (1 << i)) == (assignment & (1 << i)));
                        let value = if conjunction {
                            matches.clone().all(|v| v)
                        } else {
                            matches.clone().any(|v| v)
                        };
                        let expected = if value ^ negate {
                            SatSearch::Satisfiable
                        } else {
                            SatSearch::Unsatisfiable
                        };
                        assert_eq!(search_binary_formula(&clauses, &mut 8192), expected, "signs={signs}, conjunction={conjunction}, negate={negate}, assignment={assignment}");
                    }
                }
            }
        }
        for unsupported in [
            "The card is not active and valid",
            "The card is active and valid or enabled",
            "The card is active or not valid",
            "The card might be active and valid",
        ] {
            assert!(
                compound_binary_formula(unsupported).is_none(),
                "{unsupported}"
            );
        }
    }

    #[test]
    fn residual_cnf_matches_exhaustive_three_variable_models() {
        let scopes: Vec<BinaryScope> = (0..3).map(|i| (vec![format!("v{i}")], 0)).collect();
        let all_clauses: Vec<Vec<BinaryLiteral>> = (0..8usize)
            .map(|mask| {
                scopes
                    .iter()
                    .enumerate()
                    .map(|(i, scope)| BinaryLiteral {
                        scope: scope.clone(),
                        value: mask & (1 << i) != 0,
                    })
                    .collect()
            })
            .collect();
        for mask in 0..256usize {
            let clauses: Vec<_> = all_clauses
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, clause)| clause.clone())
                .collect();
            let models: Vec<_> = (0..8usize)
                .filter(|&model| {
                    (0..8usize)
                        .filter(|i| mask & (1 << i) != 0)
                        .all(|i| model != (i ^ 7))
                })
                .collect();
            for (i, scope) in scopes.iter().enumerate() {
                for value in [false, true] {
                    let claim = BinaryLiteral {
                        scope: scope.clone(),
                        value,
                    };
                    let matches = |model: &usize| (*model & (1 << i) != 0) == value;
                    let expected = if models.is_empty() {
                        BinaryConstraintResult::Inconsistent
                    } else if models.iter().all(matches) {
                        BinaryConstraintResult::Entailed(true)
                    } else if models.iter().all(|model| !matches(model)) {
                        BinaryConstraintResult::Entailed(false)
                    } else {
                        BinaryConstraintResult::Undetermined
                    };
                    assert_eq!(
                        residual_cnf_constraint_result(&clauses, &BTreeMap::new(), &claim, 8192),
                        expected,
                        "mask={mask}, variable={i}, value={value}"
                    );
                }
            }
        }
        let claim = BinaryLiteral {
            scope: scopes[0].clone(),
            value: true,
        };
        assert_eq!(
            residual_cnf_constraint_result(&all_clauses, &BTreeMap::new(), &claim, 0),
            BinaryConstraintResult::BudgetExhausted
        );
        assert_eq!(
            residual_cnf_constraint_result(&all_clauses, &BTreeMap::new(), &claim, 1),
            BinaryConstraintResult::BudgetExhausted
        );
        let known = BTreeMap::from([(claim.scope.clone(), true)]);
        // The residual solver receives only clauses with unassigned scopes.
        let other = vec![vec![
            BinaryLiteral {
                scope: scopes[1].clone(),
                value: true,
            },
            BinaryLiteral {
                scope: scopes[2].clone(),
                value: true,
            },
        ]];
        assert_eq!(
            residual_cnf_constraint_result(&other, &known, &claim, 0),
            BinaryConstraintResult::BudgetExhausted
        );
        assert_eq!(
            residual_cnf_constraint_result(&other, &known, &claim, 8192),
            BinaryConstraintResult::Entailed(true)
        );
    }

    #[test]
    fn unresolved_binary_constraints_match_exhaustive_two_variable_models() {
        let a = (vec!["a".to_string()], 0);
        let b = (vec!["b".to_string()], 0);
        let alternatives = [(false, false), (false, true), (true, false), (true, true)];
        for mask in 0..16usize {
            let clauses: Vec<_> = alternatives
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, &(x, y))| {
                    (
                        BinaryLiteral {
                            scope: a.clone(),
                            value: x,
                        },
                        BinaryLiteral {
                            scope: b.clone(),
                            value: y,
                        },
                    )
                })
                .collect();
            let models: Vec<_> = alternatives
                .iter()
                .copied()
                .filter(|&(x, y)| {
                    clauses
                        .iter()
                        .all(|(left, right)| x == left.value || y == right.value)
                })
                .collect();
            for (scope, position) in [(&a, 0), (&b, 1)] {
                for value in [false, true] {
                    let claim = BinaryLiteral {
                        scope: scope.clone(),
                        value,
                    };
                    let matches =
                        |&(x, y): &(bool, bool)| (if position == 0 { x } else { y }) == value;
                    let expected = if models.is_empty() {
                        BinaryConstraintResult::Inconsistent
                    } else if models.iter().all(matches) {
                        BinaryConstraintResult::Entailed(true)
                    } else if models.iter().all(|model| !matches(model)) {
                        BinaryConstraintResult::Entailed(false)
                    } else {
                        BinaryConstraintResult::Undetermined
                    };
                    assert_eq!(
                        unresolved_binary_constraint_result(&clauses, &BTreeMap::new(), &claim),
                        expected,
                        "mask={mask}, position={position}, value={value}"
                    );
                }
            }
        }
        let inconsistent = "The card is active or valid. The card is not valid. The terminal is active or valid. The terminal is active or invalid. The terminal is inactive or valid. The terminal is inactive or invalid.";
        assert_eq!(
            binary_disjunction_elimination(inconsistent, "The card is active"),
            None
        );
    }

    #[test]
    fn shared_binary_state_parser_preserves_source_and_requires_unambiguous_scope() {
        for (text, left, right, prefix) in [
            (
                "The card is active and not valid",
                "The card is active",
                "not valid",
                "The card is",
            ),
            (
                "The card is not active and is valid",
                "The card is not active",
                "is valid",
                "The card",
            ),
            (
                "O cartão está ativo e válido",
                "O cartão está ativo",
                "válido",
                "O cartão está",
            ),
            (
                "O cartão não está ativo e está válido",
                "O cartão não está ativo",
                "está válido",
                "O cartão",
            ),
            (
                "O cartão está ativo e não está válido",
                "O cartão está ativo",
                "não está válido",
                "O cartão",
            ),
        ] {
            let (actual_left, actual_right, actual_prefix) =
                coordinated_shared_binary_states(text).expect(text);
            assert_eq!(
                (actual_left, actual_right, actual_prefix.as_str()),
                (left, right, prefix)
            );
            assert!(
                text.contains(actual_left)
                    && text.contains(actual_right)
                    && text.contains(&actual_prefix)
            );
        }
        for text in [
            "The card is not active and valid",
            "O cartão não está ativo e válido",
            "The card is active or valid",
            "The card is active and valid?",
            "If the card is active and valid",
            "The card is active and the terminal is valid",
            "The card is active and maybe valid",
            "The card is active and valid and enabled",
            "The certificate was reviewed and signed by the inspector",
            "\"The card is active and valid\"",
        ] {
            assert!(coordinated_shared_binary_states(text).is_none(), "{text}");
        }
    }

    #[test]
    fn explicit_binary_conflict_indices_require_opposite_same_entity_observations() {
        let options = [
            "The disconnect of Switchboard 814 is open",
            "The disconnect of Switchboard 814 is closed",
        ];
        assert_eq!(
            atomic_binary_conflict_indices(
                &[
                    "The disconnect of Switchboard 814 is open",
                    "The disconnect of Switchboard 814 is closed",
                ],
                &options,
            ),
            Some(vec![0, 1])
        );
        assert!(atomic_binary_conflict_indices(
            &[
                "The disconnect of Switchboard 814 is open",
                "The disconnect of Switchboard 815 is closed",
            ],
            &options,
        )
        .is_none());
        assert!(atomic_binary_conflict_indices(
            &[
                "The disconnect of Switchboard 814 is open",
                "The disconnect of Switchboard 0814 is closed",
            ],
            &options,
        )
        .is_none());
        assert!(atomic_binary_conflict_indices(
            &[
                "The disconnect of Switchboard 814 is open",
                "The disconnect of Switchboard 814 may be closed",
            ],
            &options,
        )
        .is_none());
    }

    #[test]
    fn coordinated_binary_state_parser_requires_complete_assertions() {
        assert_eq!(
            coordinated_binary_states("The card is active, and the terminal is not active"),
            Some(("The card is active", "the terminal is not active"))
        );
        assert_eq!(
            coordinated_binary_states("O cartão não está ativo e o terminal está ativo"),
            Some(("O cartão não está ativo", "o terminal está ativo"))
        );
        for text in [
            "If the card is active and the terminal is active",
            "The card is active or the terminal is active",
            "The card is active and the terminal is active?",
            "The card is active and valid",
            "The card is active and the terminal might be active",
            "The certificate was reviewed and signed by the inspector",
            "The card is active and the terminal is active and the server is active",
            "\"The card is active and the terminal is active\"",
        ] {
            assert!(coordinated_binary_states(text).is_none(), "{text}");
        }
    }

    #[test]
    fn negation_scope_stops_at_a_conjunction() {
        let state = "The refund was never issued and the customer is still waiting.";
        let evidence = analyze(state, "is the customer waiting for a refund?");
        assert!(
            evidence.contradicting.is_empty(),
            "negation leaked: {evidence:?}"
        );
    }
}
