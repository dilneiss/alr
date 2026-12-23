//! Canonical 4-state Noul semantic reasoning specialist (V9.3).
//!
//! Combines multi-clause epistemic parsing (conditionals, hypotheticals, hedging,
//! reported claims, explicit self-corrections), bilingual EN/PT-BR negation &
//! negative-concord handling, structured quantity/duration/currency comparison,
//! transitive subject-object role-swap checks, temporal consistency, and entity
//! isolation with the pure-Rust V9.3 neural sequence + cross-attention relation
//! encoder when loaded in `SemanticCompilerModel`.

use crate::cache_policy::DecisionCacheEpoch;
use crate::jev_playground::NoulDecisionState;
use crate::noul_evidence::ANTONYMS;
use crate::quantity::{
    evaluate_quantitative_entailment, extract_quantity_evidence, has_genuine_quantity_conflict,
    ComparatorKind, QuantitativeVerdict,
};
use crate::semantic_compiler::SemanticCompilerModel;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

pub const NUM_STRUCTURAL_REL_FEATURES: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RelationLabel3Way {
    Entailment,
    Contradiction,
    Neutral,
}

impl RelationLabel3Way {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Entailment => "ENTAILMENT",
            Self::Contradiction => "CONTRADICTION",
            Self::Neutral => "NEUTRAL",
        }
    }

    pub fn from_index(idx: usize) -> Self {
        match idx {
            0 => Self::Entailment,
            1 => Self::Contradiction,
            _ => Self::Neutral,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    None,
    Polarity,
    Quantity,
    RoleSwap,
    EntityMismatch,
    Temporal,
    Modality,
}

impl ConflictKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Polarity => "polarity",
            Self::Quantity => "quantity",
            Self::RoleSwap => "role_swap",
            Self::EntityMismatch => "entity_mismatch",
            Self::Temporal => "temporal",
            Self::Modality => "modality",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceSourceTag {
    Authoritative,
    Correction,
    Interrogative,
    ReportedClaim,
    ConditionalHypothetical,
    Hedged,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClauseSpan {
    pub index: usize,
    pub text: String,
    pub folded: String,
    pub source: EvidenceSourceTag,
    pub is_factual: bool,
    pub is_correction: bool,
    pub superseded: bool,
    pub negated_polarity: bool,
    pub temporal_tag: String,
    /// Inference-only subject copied from the preceding coordinated clause.
    /// The original text remains available for exact evidence attribution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inherited_subject: Option<String>,
}

impl ClauseSpan {
    fn inference_text(&self) -> std::borrow::Cow<'_, str> {
        match &self.inherited_subject {
            Some(subject) => std::borrow::Cow::Owned(format!("{subject} {}", self.text)),
            None => std::borrow::Cow::Borrowed(&self.text),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoulEvidenceSlot {
    pub clause_idx: usize,
    pub text: String,
    pub source: EvidenceSourceTag,
    pub negated_polarity: bool,
    pub superseded_by_correction: bool,
    pub entail_score: f64,
    pub contradict_score: f64,
    pub neutral_score: f64,
    pub conflict_kind: ConflictKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoulOperatingDecision {
    pub state: NoulDecisionState,
    pub decided: bool,
    pub confidence: f64,
    pub margin: f64,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoulCalibrationProfile {
    pub accept_entail_threshold: f64,
    pub accept_contradict_threshold: f64,
    pub conflict_threshold: f64,
    pub min_margin: f64,
}

impl Default for NoulCalibrationProfile {
    fn default() -> Self {
        Self {
            accept_entail_threshold: 0.56,
            accept_contradict_threshold: 0.54,
            conflict_threshold: 0.48,
            min_margin: 0.14,
        }
    }
}

impl NoulCalibrationProfile {
    pub fn conservative() -> Self {
        Self {
            accept_entail_threshold: 0.72,
            accept_contradict_threshold: 0.70,
            conflict_threshold: 0.62,
            min_margin: 0.28,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoulV93Outcome {
    pub state: NoulDecisionState,
    pub relation: String,
    pub relation_probs: [f64; 3],
    pub confidence: f64,
    pub decided: bool,
    pub conflict_kind: ConflictKind,
    pub balanced: NoulOperatingDecision,
    pub conservative: NoulOperatingDecision,
    pub evidence_items: Vec<NoulEvidenceSlot>,
    /// Original zero-based record indices forming a verified inconsistent
    /// subset. This is a diagnostic, not a vote against the proposition.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joint_conflict_records: Vec<usize>,
    pub reason: String,
    pub used_neural_encoder: bool,
    pub action_authorized: bool,
}

const V93_EXTRA_ANTONYMS: &[(&str, &str)] = &[
    ("expired", "valid"),
    ("expirado", "valido"),
    ("expirada", "valida"),
    ("revoked", "valid"),
    ("revogado", "valido"),
    ("revoked", "active"),
    ("revogado", "ativo"),
    ("private", "public"),
    ("private", "publicly"),
    ("privado", "publico"),
    ("privada", "publica"),
    ("wrong", "correct"),
    ("errado", "correto"),
    ("errada", "correta"),
    ("within", "exceed"),
    ("within", "exceeded"),
    ("within", "above"),
    ("dentro", "acima"),
    ("abaixo", "acima"),
    ("empty", "full"),
    ("vazio", "cheio"),
    ("approved", "rejected"),
    ("approved", "denied"),
    ("aprovado", "rejeitado"),
    ("aprovado", "negado"),
    ("paid", "unpaid"),
    ("pago", "nao pago"),
    ("renewed", "expired"),
    ("renovado", "expirado"),
    ("open", "closed"),
    ("aberto", "fechado"),
    ("aberta", "fechada"),
    ("released", "held"),
    ("released", "frozen"),
    ("released", "blocked"),
    ("released", "locked"),
    ("free", "blocked"),
    ("unlocked", "locked"),
    ("liberado", "retido"),
    ("liberado", "congelado"),
    ("liberado", "bloqueado"),
    ("livre", "bloqueado"),
    ("livres", "bloqueados"),
    ("liberada", "retida"),
    ("online", "offline"),
    ("deferido", "indeferido"),
    ("deferida", "indeferida"),
    ("deferiu", "indeferiu"),
    ("aprovado", "reprovado"),
    ("aprovou", "reprovou"),
    ("aprovada", "reprovada"),
    ("approved", "canceled"),
    ("approved", "cancelled"),
    ("aprovada", "cancelada"),
    ("aprovado", "cancelado"),
    ("postponed", "completed"),
    ("adiado", "concluido"),
    ("passed", "detained"),
    ("verde", "retido"),
    ("carries", "missing"),
    ("trancada", "reabertura"),
    ("trancado", "reaberto"),
    ("locked", "reopened"),
    ("cleared", "held"),
    ("cleared", "detained"),
    ("waived", "charged"),
    ("waived", "billed"),
    ("isento", "cobrado"),
    ("included", "excluded"),
    ("incluido", "excluido"),
    ("enabled", "disabled"),
    ("ativado", "desativado"),
    ("granted", "denied"),
    ("granted", "refused"),
    ("concedido", "negado"),
    ("concedido", "recusado"),
    ("passed", "failed"),
    ("passou", "falhou"),
    ("compliant", "violated"),
    ("conforme", "violado"),
    ("settled", "pending"),
    ("quitado", "pendente"),
    ("roaming", "domestic"),
    ("present", "absent"),
    ("presente", "ausente"),
    ("active", "suspended"),
    ("active", "terminated"),
    ("ativo", "suspenso"),
    ("ativo", "encerrado"),
    ("refundable", "nonrefundable"),
    ("reembolsavel", "irreembolsavel"),
    ("regular", "condenada"),
    ("congelada", "degelo"),
    ("livre", "onus"),
    ("quitado", "aberto"),
    ("quitada", "aberta"),
    ("watertight", "leaks"),
    ("watertight", "leak"),
    ("aprovado", "bloqueado"),
    ("aprovada", "bloqueada"),
    ("approved", "blocked"),
    ("deferido", "bloqueado"),
    ("deferida", "bloqueada"),
    ("liberado", "bloqueado"),
    ("granted", "blocked"),
    ("retuvo", "circulo"),
    ("retido", "liberado"),
    ("retained", "released"),
];

pub(crate) fn normalize_question_to_statement(prop: &str) -> String {
    let trimmed = prop.trim().trim_end_matches('?').trim();
    let lower = fold_ascii_lower(trimmed);
    for aux in [
        "is ", "was ", "are ", "were ", "did ", "does ", "do ", "has ", "have ", "can ", "could ",
        "will ", "would ", "houve ",
    ] {
        if let Some(rest) = lower.strip_prefix(aux) {
            if rest.split_whitespace().count() >= 2 {
                // Strip auxiliary token cleanly preserving remaining words.
                return trimmed[aux.len().min(trimmed.len())..].trim().to_string();
            }
        }
    }
    trimmed.to_string()
}

/// ASCII case-folding + Portuguese/Spanish diacritic strip for robust bilingual matching.
pub fn fold_ascii_lower(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        out.push(fold_char(ch));
    }
    out
}

fn fold_char(ch: char) -> char {
    match ch.to_ascii_lowercase() {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ç' | 'Ç' => 'c',
        'ñ' | 'Ñ' => 'n',
        other => other,
    }
}

/// Keep byte-boundary correspondence when a multi-byte accent folds to ASCII.
/// An offset found in the folded string is never a slice index into the source.
fn fold_with_offsets(input: &str) -> (String, Vec<usize>) {
    let mut folded = String::with_capacity(input.len());
    let mut offsets = Vec::with_capacity(input.len() + 1);
    for (offset, ch) in input.char_indices() {
        let mapped = fold_char(ch);
        offsets.extend(std::iter::repeat_n(offset, mapped.len_utf8()));
        folded.push(mapped);
    }
    offsets.push(input.len());
    (folded, offsets)
}

pub fn tokenize_folded_words(text: &str) -> Vec<String> {
    let folded = fold_ascii_lower(text);
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in folded.chars() {
        if ch.is_ascii_alphanumeric() || ch == '\'' || ch == '-' {
            cur.push(ch);
        } else if !cur.is_empty() {
            let trimmed = cur.trim_matches(|c| c == '\'' || c == '-');
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
            cur.clear();
        }
    }
    if !cur.is_empty() {
        let trimmed = cur.trim_matches(|c| c == '\'' || c == '-');
        if !trimmed.is_empty() {
            out.push(trimmed.to_string());
        }
    }
    out
}

const STOPWORDS_EN_PT: &[&str] = &[
    "the", "a", "an", "and", "or", "is", "are", "was", "were", "be", "been", "being", "to", "of",
    "in", "on", "for", "with", "at", "by", "from", "as", "that", "this", "it", "its", "their",
    "they", "them", "he", "she", "we", "you", "your", "our", "have", "has", "had", "do", "does",
    "did", "o", "a", "os", "as", "um", "uma", "uns", "umas", "e", "ou", "de", "do", "da", "dos",
    "das", "em", "no", "na", "nos", "nas", "por", "para", "com", "sem", "que", "se", "ele", "ela",
    "eles", "elas", "isso", "isto", "foi", "era", "ser", "esta", "estao", "estava", "ter", "tem",
    "teve", "tinha", "seu", "sua", "seus", "suas", "ao", "aos", "pelo", "pela", "mais", "como",
    "ja", "ainda", "tambem", "el", "la", "los", "las", "un", "una", "unos", "unas", "del", "al",
    "en", "con", "sin", "lo",
];

pub fn stem_content_en_pt(tok: &str) -> String {
    if tok.is_ascii() && !tok.bytes().any(|b| b.is_ascii_uppercase()) {
        return stem_lower_en_pt(tok);
    }
    stem_lower_en_pt(&fold_ascii_lower(tok))
}

fn stem_lower_en_pt(t: &str) -> String {
    if t.len() <= 3 {
        return t.to_string();
    }
    match t {
        "paid" => return "pay".to_string(),
        "sent" => return "send".to_string(),
        "sold" => return "sell".to_string(),
        "held" => return "hold".to_string(),
        "wrote" | "written" => return "writ".to_string(),
        "spoke" | "spoken" => return "speak".to_string(),
        "gave" | "given" => return "giv".to_string(),
        "took" | "taken" => return "tak".to_string(),
        "succeed" | "succeeded" | "succeeds" | "succeeding" => return "succeed".to_string(),
        "exceed" | "exceeded" | "exceeds" | "exceeding" => return "exceed".to_string(),
        "proceed" | "proceeded" | "proceeds" | "proceeding" => return "proceed".to_string(),
        "need" | "needed" | "needs" | "needing" => return "need".to_string(),
        "pagou" | "paga" | "pago" | "pagar" => return "pag".to_string(),
        "entregou" | "entregue" | "entregar" => return "entreg".to_string(),
        "houve" | "havia" => return "hav".to_string(),
        "aduana" | "aduanas" | "aduanera" | "aduaneras" | "aduanero" | "aduaneros" => {
            return "aduan".to_string()
        }
        _ => {}
    }
    for suf in [
        "amentos", "amento", "acoes", "acao", "ments", "ment", "tions", "tion", "sions", "sion",
        "mente", "idades", "idade", "iendo", "ando", "endo", "indo", "ieron", "aram", "eram",
        "iram", "ados", "adas", "idos", "idas", "ado", "ada", "ido", "ida", "iu", "io", "ou", "ed",
        "ing", "ers", "er", "es", "s",
    ] {
        if let Some(base) = t.strip_suffix(suf) {
            if base.len() >= 3 {
                // Unify silent trailing 'e' ("arrive" -> "arriv", "issue" -> "issu").
                if base.len() >= 5 && base.ends_with('e') && !base.ends_with("ee") {
                    return base[..base.len() - 1].to_string();
                }
                return base.to_string();
            }
        }
    }
    if t.len() >= 5 && t.ends_with('e') && !t.ends_with("ee") {
        return t[..t.len() - 1].to_string();
    }
    t.to_string()
}

fn stemmed_antonyms() -> &'static [(String, String)] {
    static PAIRS: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    PAIRS.get_or_init(|| {
        ANTONYMS
            .iter()
            .chain(V93_EXTRA_ANTONYMS.iter())
            .map(|(a, b)| (stem_content_en_pt(a), stem_content_en_pt(b)))
            .collect()
    })
}

pub fn content_stems(text: &str) -> Vec<String> {
    let mut words = tokenize_folded_words(text);
    // Emphatic and plain negation express the same polarity. Keep the
    // canonical negative token for structural overlap rather than treating
    // the intensifier as another entity or predicate.
    for span in crate::noul_evidence::emphatic_negation_spans(&words)
        .into_iter()
        .rev()
    {
        let marker = if words[span.start] == "de" {
            "nao"
        } else {
            "not"
        };
        words.splice(span, std::iter::once(marker.to_string()));
    }
    words
        .into_iter()
        .filter(|w| w.len() >= 2 && !STOPWORDS_EN_PT.contains(&w.as_str()))
        .map(|w| stem_content_en_pt(&w))
        .collect()
}

/// Convert JSON or raw runtime state text into readable proposition text cleanly.
pub fn normalize_state_text_for_noul(raw_state: &str) -> String {
    let trimmed = raw_state.trim();
    if trimmed.starts_with('{') {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(trimmed) {
            let mut msg_parts = Vec::new();
            let mut kv_parts = Vec::new();
            collect_state_fields("", &map, &mut msg_parts, &mut kv_parts);
            if msg_parts.is_empty() {
                return kv_parts.join(". ");
            }
            if kv_parts.is_empty() {
                return msg_parts.join(". ");
            }
            return format!("{}. {}", msg_parts.join(". "), kv_parts.join("; "));
        }
    }
    trimmed.to_string()
}

fn collect_state_fields(
    prefix: &str,
    map: &serde_json::Map<String, Value>,
    msgs: &mut Vec<String>,
    kvs: &mut Vec<String>,
) {
    const MSG_KEYS: &[&str] = &[
        "mensagem",
        "mensagem_cliente",
        "texto",
        "texto_cliente",
        "message",
        "body",
        "descricao",
        "assunto",
        "query",
        "utterance",
        "input",
    ];
    for (k, v) in map {
        let key_norm = fold_ascii_lower(k);
        let path = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            Value::Object(nested) => collect_state_fields(&path, nested, msgs, kvs),
            Value::String(s) if !s.trim().is_empty() => {
                if MSG_KEYS.iter().any(|mk| *mk == key_norm) {
                    msgs.push(s.trim().to_string());
                } else {
                    kvs.push(format!("{path} is {}", s.trim()));
                }
            }
            Value::Number(n) => kvs.push(format!("{path} is {n}")),
            Value::Bool(b) => kvs.push(format!("{path} is {b}")),
            _ => {}
        }
    }
}

/// A passive coordinated predicate can share both its subject and auxiliary
/// with the preceding predicate. Splitting it creates a subjectless fragment
/// that cannot be assessed as an independent assertion.
fn shared_passive_predicate(left: &str, right: &str) -> bool {
    fn regular_participle(word: &str) -> bool {
        word.len() >= 4
            && [
                "ed", "ado", "ada", "ados", "adas", "ido", "ida", "idos", "idas",
            ]
            .iter()
            .any(|suffix| word.ends_with(suffix))
    }
    let Some(last) = left.split_whitespace().next_back() else {
        return false;
    };
    let mut rhs = right.split_whitespace();
    let Some(first) = rhs.next() else {
        return false;
    };
    // Restrict this to overt passive-agent complements, not arbitrary verbs
    // after a conjunction. Contrast markers and independent subjects still split.
    regular_participle(last.trim_matches(|c: char| !c.is_alphanumeric()))
        && regular_participle(first)
        && matches!(
            rhs.next(),
            Some("by" | "por" | "pelo" | "pela" | "pelos" | "pelas")
        )
}

fn split_discourse_clauses(text: &str) -> Vec<(String, Option<String>)> {
    let normalized = text
        .replace('\r', "\n")
        .replace('!', ".")
        .replace(';', ". ")
        .replace(" -> ", ". ")
        .replace('\n', ". ");
    let mut sentences = Vec::new();
    let mut sent_start = 0usize;
    let bytes = normalized.as_bytes();
    for i in 0..bytes.len() {
        if matches!(bytes[i], b'.' | b'?') {
            let prev_digit = i > 0 && bytes[i - 1].is_ascii_digit();
            let next_digit = i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit();
            if bytes[i] == b'?' || !(prev_digit && next_digit) {
                let end = i + usize::from(bytes[i] == b'?');
                sentences.push(&normalized[sent_start..end]);
                sent_start = i + 1;
            }
        }
    }
    if sent_start < normalized.len() {
        sentences.push(&normalized[sent_start..]);
    }
    let mut raw_pieces = Vec::new();
    for sent in sentences {
        let s = sent.trim();
        if s.is_empty() {
            continue;
        }
        if let Some((left, right)) = crate::noul_evidence::binary_assertion_then_question(s) {
            raw_pieces.push((left.to_string(), None));
            raw_pieces.push((right.to_string(), None));
            continue;
        }
        // Do not turn a coordinated question into independent assertions.
        if s.ends_with('?') || crate::noul_evidence::has_reported_question(&fold_ascii_lower(s)) {
            raw_pieces.push((s.to_string(), None));
            continue;
        }
        if crate::noul_evidence::has_ambiguous_binary_negation(s)
            || crate::noul_evidence::has_binary_disjunction(s)
        {
            raw_pieces.push((s.to_string(), None));
            continue;
        }
        if let Some((left, right)) = crate::noul_evidence::coordinated_binary_states(s) {
            raw_pieces.push((left.to_string(), None));
            raw_pieces.push((right.to_string(), None));
            continue;
        }
        if let Some((left, right, prefix)) =
            crate::noul_evidence::coordinated_shared_binary_states(s)
        {
            raw_pieces.push((left.to_string(), None));
            raw_pieces.push((right.to_string(), Some(prefix)));
            continue;
        }
        let (lower, source_offsets) = fold_with_offsets(s);
        let pivots = [
            ", however ",
            ", but ",
            ", although ",
            ", though ",
            ", whereas ",
            ", while ",
            ", so ",
            ", actually ",
            ", and ",
            ", e ",
            ", porem ",
            ", mas ",
            ", contudo ",
            ", entretanto ",
            ", embora ",
            ", na verdade ",
            ", retificando ",
        ];
        let mut start = 0usize;
        let mut split_points = Vec::new();
        for piv in pivots {
            let mut search_from = 0usize;
            while let Some(pos) = lower[search_from..].find(piv) {
                let abs_pos = search_from + pos;
                let shared = matches!(piv, ", and " | ", e ")
                    && shared_passive_predicate(&lower[..abs_pos], &lower[abs_pos + piv.len()..]);
                let is_copula = piv == ", e "
                    && matches!(
                        &s[source_offsets[abs_pos + 2]..source_offsets[abs_pos + 3]],
                        "é" | "É"
                    );
                if !shared && !is_copula && abs_pos > 3 && abs_pos < lower.len() {
                    split_points.push(source_offsets[abs_pos]);
                }
                search_from = abs_pos + piv.len();
            }
        }
        // Also split bare coordinating / adversative clauses (" but " / " mas " / " however " /
        // " and " / " e " / " while " / " whereas ") when both halves carry substantive predicates.
        for conj in [
            " but ",
            " mas ",
            " however ",
            " porem ",
            " contudo ",
            " entretanto ",
            " yet ",
            " although ",
            " embora ",
            " while ",
            " whereas ",
            " enquanto ",
            " and ",
            " e ",
        ] {
            let is_contrast = matches!(
                conj,
                " but "
                    | " mas "
                    | " however "
                    | " porem "
                    | " contudo "
                    | " entretanto "
                    | " yet "
                    | " although "
                    | " embora "
            );
            let min_words = if is_contrast { 2 } else { 3 };
            let mut search_from = 0usize;
            while let Some(pos) = lower[search_from..].find(conj) {
                let abs_pos = search_from + pos;
                let pt_copula_e = conj == " e " && {
                    let rhs = lower[abs_pos + conj.len()..].trim_start();
                    matches!(
                        &s[source_offsets[abs_pos + 1]..source_offsets[abs_pos + 2]],
                        "é" | "É"
                    ) || rhs.starts_with("de ")
                        || rhs.starts_with("no ")
                        || rhs.starts_with("na ")
                        || rhs.starts_with("um ")
                        || rhs.starts_with("uma ")
                        || rhs.starts_with("ate ")
                        || rhs.starts_with("ao ")
                        || rhs.starts_with("em ")
                };
                let shared = matches!(conj, " and " | " e ")
                    && shared_passive_predicate(&lower[..abs_pos], &lower[abs_pos + conj.len()..]);
                if !shared && !pt_copula_e && abs_pos > 5 && abs_pos + conj.len() + 5 < lower.len()
                {
                    let left_wc = lower[..abs_pos].split_whitespace().count();
                    let right_wc = lower[abs_pos + conj.len()..].split_whitespace().count();
                    if left_wc >= min_words && right_wc >= min_words {
                        split_points.push(source_offsets[abs_pos]);
                    }
                }
                search_from = abs_pos + conj.len();
            }
        }
        split_points.sort_unstable();
        split_points.dedup();
        let trim_clause_edge = |raw: &str| -> String {
            let mut out = raw.trim().trim_start_matches(',').trim();
            for pfx in [
                "and ",
                "so ",
                "but ",
                "however ",
                "yet ",
                "although ",
                "while ",
                "whereas ",
                "e ",
                "mas ",
                "porem ",
                "contudo ",
                "entretanto ",
                "embora ",
                "enquanto ",
            ] {
                let (folded, offsets) = fold_with_offsets(out);
                if folded.starts_with(pfx)
                    && !(pfx == "e " && matches!(&out[..offsets[1]], "é" | "É"))
                {
                    out = out[offsets[pfx.len()]..].trim();
                }
            }
            out.to_string()
        };
        if split_points.is_empty() {
            raw_pieces.push((s.to_string(), None));
        } else {
            let mut previous: Option<String> = None;
            let inherited = |prior: Option<&str>, raw: &str| {
                let leading = fold_ascii_lower(raw.trim().trim_start_matches(',').trim());
                if !["but ", "and ", "mas ", "e "]
                    .iter()
                    .any(|prefix| leading.starts_with(prefix))
                {
                    return None;
                }
                crate::noul_evidence::inherited_subject(prior?, &trim_clause_edge(raw))
            };
            for pt in split_points {
                if pt > start && s.is_char_boundary(start) && s.is_char_boundary(pt) {
                    let piece = trim_clause_edge(&s[start..pt]);
                    if !piece.is_empty() {
                        let subject = inherited(previous.as_deref(), &s[start..pt]);
                        previous = Some(piece.clone());
                        raw_pieces.push((piece, subject));
                    }
                    start = pt;
                }
            }
            if start < s.len() && s.is_char_boundary(start) {
                let tail = trim_clause_edge(&s[start..]);
                if !tail.is_empty() {
                    let subject = inherited(previous.as_deref(), &s[start..]);
                    raw_pieces.push((tail, subject));
                }
            }
        }
    }
    if raw_pieces.is_empty() && !text.trim().is_empty() {
        raw_pieces.push((text.trim().to_string(), None));
    }
    raw_pieces
}

const CONDITIONAL_MARKERS: &[&str] = &[
    "if ",
    "unless ",
    "suppose ",
    "what if",
    "hypothetically",
    "were to ",
    "would have ",
    "could have ",
    "should have ",
    "se tivesse",
    "se houvesse",
    "caso ",
    "a menos que",
    "suponha ",
    "hipoteticamente",
    "teria ",
    "poderia ter",
    "fosse ",
];

const HEDGED_MARKERS: &[&str] = &[
    "maybe ",
    "perhaps ",
    "might ",
    "possibly",
    "unclear",
    "unconfirmed",
    "unverified",
    "not confirmed",
    "not verified",
    "rumor",
    "rumour",
    "allegedly",
    "apparently",
    "supposedly",
    "purportedly",
    "tentative",
    "provisional",
    "draft",
    "speculat",
    "could be",
    "may be",
    "talvez",
    "possivelmente",
    "incerto",
    "nao confirmado",
    "nao confirmada",
    "nao verificado",
    "nao verificada",
    "sem confirmacao",
    "rumores",
    "boato",
    "aparentemente",
    "supostamente",
    "presumivelmente",
    "provisorio",
    "rascunho",
    "suspeita-se",
    "pode ser que",
    "ainda em analise",
];

const REPORTED_MARKERS: &[&str] = &[
    "customer said",
    "customer claimed",
    "user said",
    "user claimed",
    "client claimed",
    "carrier says",
    "carrier said",
    "transportadora afirma",
    "cliente confirma",
    "customer confirms",
    "according to",
    "reportedly",
    "someone mentioned",
    "ops says",
    "audit reports",
    "cliente disse",
    "cliente afirmou",
    "cliente alegou",
    "usuario disse",
    "segundo o cliente",
    "relatou que",
    "alegou que",
    "disseram que",
];

const CORRECTION_MARKERS: &[&str] = &[
    "actually",
    "correction:",
    "update:",
    "updated:",
    "wait, no",
    "scratch that",
    "instead,",
    "after all,",
    "turns out",
    "in fact,",
    "revised to",
    "amended to",
    "corrected to",
    "na verdade",
    "na realidade",
    "retificando",
    "corrigindo",
    "corrigido para",
    "revisado para",
    "apos verificacao",
    "atualizacao:",
    "atualizacao,",
    "mudei",
    "afinal,",
    "em vez disso",
];

const REPORTING_FRAME_VERBS: &[&str] = &[
    " says ",
    " said ",
    " claims ",
    " claimed ",
    " alleges ",
    " alleged ",
    " states that ",
    " stated that ",
    " reports that ",
    " reported that ",
    " confirms ",
    " confirms that ",
    " afirma que ",
    " afirmou que ",
    " alega que ",
    " alegou que ",
    " relata que ",
    " relatou que ",
    " confirma que ",
    " confirmou que ",
    " segundo o ",
    " segundo a ",
    " de acordo com ",
];

fn has_reporting_attribution_frame(folded: &str) -> bool {
    if REPORTED_MARKERS.iter().any(|m| folded.contains(m)) {
        return true;
    }
    let padded = format!(" {folded} ");
    if padded.contains(" not confirm")
        || padded.contains(" didn't confirm")
        || padded.contains(" didnt confirm")
        || padded.contains(" nao confirm")
    {
        return false;
    }
    REPORTING_FRAME_VERBS.iter().any(|m| padded.contains(m))
}

fn strip_reporting_prefix(text: &str) -> String {
    let trimmed = text.trim();
    let (folded, source_offsets) = fold_with_offsets(trimmed);
    let cues = [
        " says that ",
        " says ",
        " said that ",
        " said ",
        " claims that ",
        " claims ",
        " claimed that ",
        " claimed ",
        " confirms that ",
        " confirms ",
        " reports that ",
        " reports ",
        " states that ",
        " alleges that ",
        " afirma que ",
        " afirmou que ",
        " confirma que ",
        " confirmou que ",
        " relata que ",
        " relatou que ",
        " alega que ",
        " alegou que ",
    ];
    // Select the outermost reporting cue, preferring the full complementizer
    // form when two cues start at the same position. Do not skip an incomplete
    // outer report to strip a later speaker. Map folded offsets back to UTF-8.
    if let Some((pos, len)) = cues
        .iter()
        .filter_map(|cue| folded.find(cue).map(|pos| (pos, cue.len())))
        .min_by_key(|&(pos, len)| (pos, std::cmp::Reverse(len)))
    {
        let start = source_offsets[pos + len];
        let tail = trimmed[start..].trim().trim_matches('"').trim();
        return if tail.split_whitespace().count() >= 2 {
            tail.to_string()
        } else {
            trimmed.to_string()
        };
    }
    if let Some((_, rhs)) = trimmed.split_once(':') {
        let tail = rhs.trim().trim_matches('"').trim();
        if tail.split_whitespace().count() >= 2 {
            return tail.to_string();
        }
    }
    trimmed.to_string()
}

/// A record can establish that a reporting act occurred without establishing
/// the truth of its embedded assertion. Only exact, unquoted, single-clause
/// asserted reporting acts qualify here. Do not erase the source or predicate,
/// equate different reporting verbs, or project a report into a world fact.
fn exact_reporting_act(state: &str, proposition: &str) -> bool {
    fn surface(text: &str) -> Option<&str> {
        let text = text.trim();
        let text = text.strip_suffix('.').unwrap_or(text).trim_end();
        (!text.is_empty()
            && text.len() <= 4096
            && text.chars().all(|c| c.is_alphanumeric() || c == ' '))
        .then_some(text)
    }
    let (Some(state), Some(claim)) = (surface(state), surface(proposition)) else {
        return false;
    };
    if state != claim {
        return false;
    }
    let clauses = split_clauses(state);
    if clauses.len() != 1
        || clauses[0].source != EvidenceSourceTag::ReportedClaim
        || clauses[0].superseded
        || clauses[0].negated_polarity
        || clauses[0].is_correction
    {
        return false;
    }
    let evidence = crate::noul_evidence::analyze(state, claim);
    evidence.outcome().0 == "affirmative"
        && evidence.coverage == 1.0
        && evidence.supporting.len() == 1
        && evidence.supporting[0].modality == "asserted"
}

fn contains_word_prefix_marker(haystack: &str, marker: &str) -> bool {
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(marker) {
        let pos = start + rel;
        let prev_ok = pos == 0
            || !haystack[..pos]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric());
        if prev_ok {
            return true;
        }
        start = pos + marker.len();
    }
    false
}

/// Clause decomposition + source/modality/correction tagging + bilingual polarity detection.
pub fn split_clauses(raw_state: &str) -> Vec<ClauseSpan> {
    split_clauses_for_window(raw_state, None)
}

fn split_clauses_for_window(
    raw_state: &str,
    query_window: Option<crate::quantity::QuantityTimeWindow>,
) -> Vec<ClauseSpan> {
    let text = normalize_state_text_for_noul(raw_state);
    let pieces = split_discourse_clauses(&text);
    let total = pieces.len();
    let mut spans = Vec::with_capacity(total);

    for (idx, (piece, inherited_subject)) in pieces.into_iter().enumerate() {
        let folded = fold_ascii_lower(&piece);
        let is_even_if = folded.contains("even if")
            || folded.contains("mesmo se")
            || folded.contains("even though")
            || folded.contains("embora ");
        let is_conditional = !is_even_if
            && (CONDITIONAL_MARKERS
                .iter()
                .any(|m| contains_word_prefix_marker(&folded, m))
                || folded.starts_with("se ")
                || folded.contains(", se "));
        let is_hedged = piece.ends_with('?')
            || crate::noul_evidence::has_ambiguous_binary_negation(&piece)
            || crate::noul_evidence::has_binary_disjunction(&piece)
            || crate::noul_evidence::has_explicit_future_projection(&piece)
            || crate::noul_evidence::has_epistemic_uncertainty(&piece)
            || HEDGED_MARKERS
                .iter()
                .any(|m| contains_word_prefix_marker(&folded, m));
        let is_reported_question = crate::noul_evidence::has_reported_question(&folded);
        let is_reported = !is_conditional
            && !is_hedged
            && !is_reported_question
            && has_reporting_attribution_frame(&folded);
        let is_correction = !is_hedged
            && !is_conditional
            && CORRECTION_MARKERS
                .iter()
                .any(|m| contains_word_prefix_marker(&folded, m));
        let is_past = (folded.contains("previously")
            || folded.contains("initially")
            || folded.contains("formerly")
            || folded.contains("yesterday")
            || folded.contains("ontem")
            || folded.contains("last week")
            || folded.contains("semana passada")
            || folded.contains("anteriormente")
            || folded.contains("inicialmente")
            || folded.contains("antes estava"))
            && idx + 1 < total;
        let is_current = folded.contains("currently")
            || folded.contains("atualmente")
            || folded.contains("today")
            || folded.contains("hoje")
            || folded.contains("now")
            || folded.contains("agora")
            || folded.contains("this afternoon")
            || folded.contains("this morning")
            || folded.contains("esta tarde")
            || folded.contains("nesta tarde")
            || folded.contains("esta manha")
            || folded.contains("minutes ago")
            || folded.contains("ha pouco");

        let source = if is_conditional {
            EvidenceSourceTag::ConditionalHypothetical
        } else if is_hedged {
            EvidenceSourceTag::Hedged
        } else if is_reported_question {
            EvidenceSourceTag::Interrogative
        } else if is_reported {
            EvidenceSourceTag::ReportedClaim
        } else if is_correction {
            EvidenceSourceTag::Correction
        } else {
            EvidenceSourceTag::Authoritative
        };

        let is_factual = matches!(
            source,
            EvidenceSourceTag::Authoritative | EvidenceSourceTag::Correction
        );
        let temporal_tag = if crate::noul_evidence::has_explicit_future_projection(&piece) {
            "future".to_string()
        } else if is_past && !is_current {
            "past".to_string()
        } else if is_current {
            "current".to_string()
        } else {
            "unspecified".to_string()
        };

        spans.push(ClauseSpan {
            index: idx,
            text: piece.clone(),
            folded,
            source,
            is_factual,
            is_correction,
            superseded: false,
            negated_polarity: analyze_clause_negation(&piece),
            temporal_tag,
            inherited_subject,
        });
    }

    // Mark earlier clauses as superseded ONLY on explicit correction OR past->current
    // polarity/state updates on the SAME predicate topic (preserving orthogonal past facts!).
    for i in 0..spans.len() {
        let later_corr = spans[i].is_correction;
        let later_cur = spans[i].temporal_tag == "current";
        if !spans[i].is_factual || (!later_corr && !later_cur) {
            continue;
        }
        let later_text = spans[i].inference_text().into_owned();
        if query_window
            .is_some_and(|window| !crate::noul_evidence::state_time_matches(&later_text, window))
        {
            continue;
        }
        let corr_stems = content_stems(&later_text);
        let corr_set: HashSet<&str> = corr_stems.iter().map(String::as_str).collect();
        let later_neg = spans[i].negated_polarity;
        for prev in spans.iter_mut().take(i) {
            if !prev.is_factual || has_scoped_entity_conflict(&later_text, &prev.inference_text()) {
                continue;
            }
            if query_window.is_some_and(|window| {
                !crate::noul_evidence::state_time_matches(&prev.inference_text(), window)
            }) {
                continue;
            }
            let prev_stems = content_stems(&prev.inference_text());
            let prev_set: HashSet<&str> = prev_stems.iter().map(String::as_str).collect();
            let overlap = corr_set.intersection(&prev_set).count();
            let ant_flip = has_antonym_pair(&prev_stems, &corr_stems);
            let temporal_supersede = query_window.is_none()
                && prev.temporal_tag == "past"
                && later_cur
                && (ant_flip || (overlap >= 1 && prev.negated_polarity != later_neg));
            if (later_corr && (overlap >= 1 || ant_flip)) || temporal_supersede {
                prev.superseded = true;
            }
        }
    }

    spans
}

pub(crate) fn is_portuguese_clause(words: &[String], raw: &str) -> bool {
    if raw.chars().any(|c| {
        matches!(
            c,
            'á' | 'à'
                | 'â'
                | 'ã'
                | 'é'
                | 'ê'
                | 'í'
                | 'ó'
                | 'ô'
                | 'õ'
                | 'ú'
                | 'ç'
                | 'Á'
                | 'À'
                | 'Â'
                | 'Ã'
                | 'É'
                | 'Ê'
                | 'Í'
                | 'Ó'
                | 'Ô'
                | 'Õ'
                | 'Ú'
                | 'Ç'
        )
    }) {
        return true;
    }
    words.iter().any(|w| {
        matches!(
            w.as_str(),
            "nao"
                | "nenhum"
                | "nenhuma"
                | "ninguem"
                | "tampouco"
                | "cobranca"
                | "extrato"
                | "cartao"
                | "conta"
                | "pedido"
                | "cliente"
                | "estorno"
                | "reembolso"
                | "fatura"
                | "endereco"
                | "boleto"
                | "pagamento"
                | "saldo"
                | "entrega"
                | "foi"
                | "foram"
                | "para"
                | "pelo"
                | "pela"
                | "uma"
                | "nos"
                | "dos"
                | "das"
                | "ao"
                | "esta"
                | "existe"
                | "houve"
        )
    })
}

/// Analyze bilingual clause polarity, handling PT-BR negative concord vs logical double negation.
pub fn analyze_clause_negation(clause: &str) -> bool {
    let words = tokenize_folded_words(clause);
    if words.is_empty() {
        return false;
    }
    let folded = words.join(" ");
    let is_pt = is_portuguese_clause(&words, clause);

    // Explicit double-negation patterns resolving to positive polarity.
    let double_neg_positive = [
        "not impossible",
        "not uncommon",
        "not without",
        "never unverified",
        "did not fail to",
        "cannot fail to",
        "nao e impossivel",
        "nao deixou de",
        "nao esta sem",
        "nao e verdade que nao",
        "nao deixa de",
    ];
    for pat in double_neg_positive {
        if folded.contains(pat) {
            return false;
        }
    }

    let neg_particles: &[&str] = &[
        "not", "never", "neither", "nor", "without", "cannot", "cant", "can't", "dont", "don't",
        "didnt", "didn't", "doesnt", "doesn't", "wont", "won't", "isnt", "isn't", "arent",
        "aren't", "wasnt", "wasn't", "werent", "weren't", "havent", "haven't", "hasnt", "hasn't",
        "nothing", "none", "nowhere", "nobody", "sem", "sin", "nunca", "jamais", "jamas",
    ];
    let pt_concord_reinforcers: &[&str] =
        &["nenhum", "nenhuma", "nada", "ninguem", "tampouco", "nem"];
    let multi_word_neg_phrases = [
        "failed to ",
        "fails to ",
        "unable to ",
        "refused to ",
        "declined to ",
        "under no circumstances",
        "on no account",
        "at no point",
        "no longer",
        "far from ",
        "ceased to ",
        "deixou de ",
        "recusou ",
        "impedido de ",
        "incapaz de ",
        "em hipotese alguma",
        "nao mais",
        "parou de ",
    ];
    let neg_morph_prefixes: &[&str] = &["un", "im", "in", "il", "ir", "des", "dis"];

    let mut neg_count = 0usize;
    let mut has_nao = false;
    let mut has_pt_concord = false;
    let mut morph_neg_count = 0usize;
    // A recognized phrase is one cue, not an additional negation on top of
    // its constituent particles. Match whole tokens and consume each span.
    let mut phrase_members = vec![false; words.len()];
    for span in crate::noul_evidence::emphatic_negation_spans(&words) {
        phrase_members[span].fill(true);
        neg_count += 1;
    }
    for pat in multi_word_neg_phrases {
        let phrase: Vec<_> = pat.split_whitespace().collect();
        for (start, window) in words.windows(phrase.len()).enumerate() {
            let end = start + phrase.len();
            if phrase_members[start..end].iter().any(|covered| *covered)
                || !window.iter().map(String::as_str).eq(phrase.iter().copied())
            {
                continue;
            }
            phrase_members[start..end].fill(true);
            neg_count += 1;
        }
    }

    for (index, w) in words.iter().enumerate() {
        if crate::noul_evidence::is_additive_focus_cue(&words, index) {
            continue;
        }
        if phrase_members[index] {
            has_nao |= matches!(w.as_str(), "nao" | "nunca" | "jamais");
            has_pt_concord |= pt_concord_reinforcers.contains(&w.as_str());
            continue;
        }
        if *w == "nao" || *w == "nunca" || *w == "jamais" {
            has_nao = true;
            neg_count += 1;
        } else if pt_concord_reinforcers.contains(&w.as_str()) {
            has_pt_concord = true;
            neg_count += 1;
        } else if *w == "no" {
            // In PT-BR, "no" is the preposition "in the".
            if !is_pt {
                neg_count += 1;
            }
        } else if neg_particles.contains(&w.as_str()) {
            neg_count += 1;
        } else if w.len() >= 6
            && neg_morph_prefixes.iter().any(|p| w.starts_with(p))
            && matches!(
                w.as_str(),
                "impossible"
                    | "impossivel"
                    | "unable"
                    | "unpaid"
                    | "unverified"
                    | "unknown"
                    | "unavailable"
                    | "invalid"
                    | "invalido"
                    | "inactive"
                    | "inativo"
                    | "unblocked"
                    | "desbloqueado"
                    | "desativado"
                    | "desabilitado"
            )
        {
            morph_neg_count += 1;
        }
    }

    // Correlative negative conjunctions (`neither ... nor ...`, `nem ... nem ...`)
    // and PT-BR negative concord (`nao ... nenhum`, `nem ... nem`, `nenhum ... sem`)
    // express ONE semantic negation, never double-negation cancellation.
    let has_neither = words.iter().any(|w| w == "neither");
    let has_nor = words.iter().any(|w| w == "nor");
    if has_neither && has_nor && morph_neg_count == 0 && !words.iter().any(|w| w == "not") {
        return true;
    }
    let nem_count = words.iter().filter(|w| w.as_str() == "nem").count();
    if (has_nao || nem_count >= 2 || has_nor) && has_pt_concord && morph_neg_count == 0 {
        return true;
    }
    if neg_count == 1
        && morph_neg_count == 1
        && (has_nao
            || words
                .iter()
                .any(|w| w == "not" || w == "isnt" || w == "isn't"))
    {
        return false;
    }
    (neg_count + morph_neg_count) % 2 == 1
}

#[derive(Debug, Clone)]
pub struct ParsedQuantity {
    pub value: f64,
    pub canonical_unit: String,
    pub comparator: QtyCmp,
    pub context_stems: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QtyCmp {
    Exact,
    AtLeast,
    GreaterThan,
    AtMost,
    LessThan,
}

pub fn extract_quantities(text: &str) -> Vec<ParsedQuantity> {
    extract_quantity_evidence(text)
        .into_iter()
        .map(|ev| ParsedQuantity {
            value: ev.canonical_f64,
            canonical_unit: ev.unit_family.canonical_tag(),
            comparator: match ev.comparator {
                ComparatorKind::Exact => QtyCmp::Exact,
                ComparatorKind::AtLeast => QtyCmp::AtLeast,
                ComparatorKind::GreaterThan => QtyCmp::GreaterThan,
                ComparatorKind::AtMost => QtyCmp::AtMost,
                ComparatorKind::LessThan => QtyCmp::LessThan,
            },
            context_stems: ev.context_stems,
        })
        .collect()
}

/// Returns `(entailed, contradicted)` quantity status between premise and hypothesis.
pub fn compare_quantities(premise: &str, hypothesis: &str) -> (bool, bool) {
    let out = evaluate_quantitative_entailment(premise, hypothesis);
    (out.entail_flag, out.contradict_flag)
}

#[derive(Debug, Clone)]
pub struct RoleTriple {
    pub actor: String,
    pub rel_stem: String,
    pub patient: String,
    pub recipient: Option<String>,
}

const TRANSITIVE_REL_ROOTS: &[&str] = &[
    "hir", "contrat", "pay", "paid", "pag", "transfer", "send", "sent", "envi", "charg", "cobr",
    "block", "bloqu", "approv", "aprov", "assign", "atribu", "refund", "reembols", "replac",
    "substitu", "notif", "deliver", "entreg", "issu", "emit", "cancel", "clos", "fech", "ment",
    "orient", "supervis", "own", "pertenc", "aud", "revis", "review", "sold", "sell", "vend",
    "told", "tell", "gave", "give", "lent", "lend", "emprest", "wrote", "writ", "escrev", "built",
    "build", "took", "take", "met", "meet", "fin", "mult", "sign", "assin", "encaminh", "forward",
];

fn extract_directional_triple(text: &str) -> Option<RoleTriple> {
    let words = tokenize_folded_words(text);
    if words.len() < 3 {
        return None;
    }
    // Check "from X to Y" / "de X para Y" directional patterns first.
    for (kw_from, kw_to) in [("from", "to"), ("de", "para")] {
        if let Some(fi) = words.iter().position(|w| w == kw_from) {
            if let Some(ti_rel) = words[fi + 1..].iter().position(|w| w == kw_to) {
                let ti = fi + 1 + ti_rel;
                if fi + 1 < ti && ti + 1 < words.len() {
                    let src = words[fi + 1..ti]
                        .iter()
                        .filter(|w| !STOPWORDS_EN_PT.contains(&w.as_str()))
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("_");
                    let dst = words[ti + 1..]
                        .iter()
                        .take(3)
                        .filter(|w| !STOPWORDS_EN_PT.contains(&w.as_str()))
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("_");
                    if !src.is_empty() && !dst.is_empty() && src != dst {
                        return Some(RoleTriple {
                            actor: src,
                            rel_stem: "transfer_dir".to_string(),
                            patient: dst.clone(),
                            recipient: Some(dst),
                        });
                    }
                }
            }
        }
    }

    for (vi, vw) in words.iter().enumerate() {
        // Match additional asymmetric actions by explicit inflected forms,
        // not arbitrary prefixes (e.g. an inspection noun is not a verb).
        let additional_relation = match vw.as_str() {
            "inspect" | "inspects" | "inspected" | "inspecting" => Some("inspect"),
            "repair" | "repairs" | "repaired" | "repairing" => Some("repair"),
            "inspeciona" | "inspecionou" | "inspecionar" | "inspecionado" | "inspecionada" => {
                Some("inspecion")
            }
            "repara" | "reparou" | "reparar" | "reparado" | "reparada" => Some("repar"),
            _ => None,
        };
        let stem = additional_relation
            .map(str::to_owned)
            .unwrap_or_else(|| stem_content_en_pt(vw));
        let matched_rel = additional_relation.is_some()
            || TRANSITIVE_REL_ROOTS
                .iter()
                .any(|root| stem.starts_with(root) || vw.starts_with(root));
        if !matched_rel || vi == 0 || vi + 1 >= words.len() {
            continue;
        }
        let is_passive = words[..vi].iter().rev().take(2).any(|w| {
            matches!(
                w.as_str(),
                "was" | "were" | "is" | "been" | "foi" | "foram" | "eh" | "sao"
            )
        }) && words[vi + 1..].iter().take(2).any(|w| {
            matches!(
                w.as_str(),
                "by" | "por" | "pelo" | "pela" | "na" | "no" | "em" | "at" | "in"
            )
        });

        let left_toks: Vec<String> = words[..vi]
            .iter()
            .filter(|w| {
                !STOPWORDS_EN_PT.contains(&w.as_str())
                    && !matches!(w.as_str(), "was" | "were" | "is" | "been" | "foi" | "foram")
                    && !matches!(w.as_str(), "not" | "nao" | "never" | "nunca" | "jamais")
            })
            .cloned()
            .collect();
        let left_tail = left_toks.len().saturating_sub(2);
        let left = left_toks[left_tail..].join("_");
        let after_verb = &words[vi + 1..];
        let recipient = after_verb
            .iter()
            .rposition(|w| matches!(w.as_str(), "to" | "for" | "para" | "ao"))
            .and_then(|pi| {
                let phrase: Vec<String> = after_verb[pi + 1..]
                    .iter()
                    .take(3)
                    .filter(|w| !STOPWORDS_EN_PT.contains(&w.as_str()))
                    .cloned()
                    .collect();
                (!phrase.is_empty()).then(|| phrase.join("_"))
            });
        let direct_stop = after_verb
            .iter()
            .position(|w| matches!(w.as_str(), "to" | "for" | "para" | "ao" | "by" | "por"))
            .unwrap_or(after_verb.len());
        let obj_slice = if is_passive {
            after_verb
        } else {
            &after_verb[..direct_stop]
        };
        let right: String = obj_slice
            .iter()
            .filter(|w| {
                !STOPWORDS_EN_PT.contains(&w.as_str())
                    && !matches!(
                        w.as_str(),
                        "to" | "for"
                            | "by"
                            | "por"
                            | "pelo"
                            | "pela"
                            | "para"
                            | "ao"
                            | "a"
                            | "na"
                            | "no"
                            | "em"
                            | "at"
                            | "in"
                    )
            })
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("_");
        let right = if right.is_empty() {
            recipient.clone().unwrap_or_default()
        } else {
            right
        };
        if left.is_empty() || right.is_empty() || left == right {
            continue;
        }
        return Some(if is_passive {
            RoleTriple {
                actor: right,
                rel_stem: stem,
                patient: left,
                recipient,
            }
        } else {
            RoleTriple {
                actor: left,
                rel_stem: stem,
                patient: right,
                recipient,
            }
        });
    }
    None
}

/// Recognize a complete, short actor/verb/patient assertion without dropping
/// time, quantity, event identifiers or other qualifiers. Explicit negation
/// belongs to the proposition's polarity, not to participant identity.
fn simple_role_frame(text: &str) -> Option<RoleTriple> {
    let words = tokenize_folded_words(text);
    let (actor, patient) = match words.as_slice() {
        [actor, _, patient] => (actor, patient),
        [actor, negation, _, patient] if negation == "nao" => (actor, patient),
        [actor, auxiliary, negation, _, patient] if auxiliary == "did" && negation == "not" => {
            (actor, patient)
        }
        _ => return None,
    };
    let frame = extract_directional_triple(text)?;
    (frame.recipient.is_none() && frame.actor == *actor && frame.patient == *patient)
        .then_some(frame)
}

fn same_simple_role_frame(left: &RoleTriple, right: &RoleTriple) -> bool {
    left.rel_stem == right.rel_stem && left.actor == right.actor && left.patient == right.patient
}

/// Detect reversed subject/object arguments across active, passive, or "from X to Y" frames.
pub fn detect_role_swap(premise: &str, hypothesis: &str) -> bool {
    if let Some(swapped) =
        crate::noul_evidence::exact_passive_recipient_role_swap(premise, hypothesis)
    {
        return swapped;
    }
    let Some(pt) = extract_directional_triple(premise) else {
        return false;
    };
    let Some(ht) = extract_directional_triple(hypothesis) else {
        return false;
    };
    // A reversed pair of participants in a different action is not a role
    // swap. Entity identities must not be stemmed or substring-matched:
    // Ann and Anna, or account A1 and A10, can be distinct participants.
    if pt.rel_stem != ht.rel_stem {
        return false;
    }
    // A simple interpersonal meeting is symmetric, unlike payment or delivery.
    if matches!(pt.rel_stem.as_str(), "met" | "meet")
        && simple_role_frame(premise).is_some()
        && simple_role_frame(hypothesis).is_some()
    {
        return false;
    }
    let role_match = |lhs: &str, rhs: &str| -> bool { !lhs.is_empty() && lhs == rhs };
    let a1 = &pt.actor;
    let a2 = &ht.actor;
    if role_match(a1, a2) {
        // A three-part action can reverse the patient and recipient while
        // keeping the actor unchanged. Require explicit, distinct arguments
        // on both sides; an omitted recipient is not evidence of a reversal.
        return match (pt.recipient.as_deref(), ht.recipient.as_deref()) {
            (Some(p_recipient), Some(h_recipient)) => {
                pt.patient != p_recipient
                    && a1 != &pt.patient
                    && a1 != p_recipient
                    && role_match(&pt.patient, h_recipient)
                    && role_match(p_recipient, &ht.patient)
            }
            _ => false,
        };
    }
    let p_objs: Vec<&str> = std::iter::once(pt.patient.as_str())
        .chain(pt.recipient.as_deref())
        .collect();
    let h_objs: Vec<&str> = std::iter::once(ht.patient.as_str())
        .chain(ht.recipient.as_deref())
        .collect();
    let actor_to_h_obj = h_objs.iter().any(|ho| role_match(a1, ho));
    let h_actor_to_p_obj = p_objs.iter().any(|po| role_match(a2, po));
    actor_to_h_obj && h_actor_to_p_obj
}

/// Extract capitalized entities and alphanumeric identifiers (`#123`, `tier-2`, names, IDs).
pub fn extract_named_entities(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut prev_low = String::new();
    for (idx, raw_tok) in text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '.' | ';' | ':'))
        .enumerate()
    {
        let tok = raw_tok
            .trim_matches(|c: char| !c.is_alphanumeric() && c != '#' && c != '-' && c != '_');
        let low = fold_ascii_lower(tok);
        let prev_is_id_noun = matches!(
            prev_low.as_str(),
            "order"
                | "pedido"
                | "ticket"
                | "id"
                | "invoice"
                | "fatura"
                | "account"
                | "conta"
                | "plan"
                | "plano"
                | "tier"
                | "version"
                | "versao"
                | "protocol"
                | "protocolo"
                | "contract"
                | "contrato"
                | "system"
                | "sistema"
                | "client"
                | "cliente"
                | "container"
                | "conteiner"
                | "lote"
                | "lot"
                | "batch"
                | "sector"
                | "setor"
                | "pallet"
                | "unit"
                | "unidade"
                | "room"
                | "sala"
                | "box"
                | "caixa"
                | "gate"
                | "rack"
                | "slot"
        );
        let is_id_code_after_noun = prev_is_id_noun
            && !tok.is_empty()
            && tok
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            && (tok.chars().any(|c| c.is_ascii_digit())
                || (tok.len() <= 3 && tok.chars().all(|c| c.is_ascii_uppercase()))
                || (tok.chars().next().is_some_and(|c| c.is_uppercase())
                    && !tok.chars().all(|c| c.is_lowercase())));
        if is_id_code_after_noun {
            out.push(format!("{prev_low}:{low}"));
        }
        if tok.len() >= 2 {
            let has_upper_mid = tok
                .chars()
                .enumerate()
                .any(|(ci, ch)| ch.is_uppercase() && (idx > 0 || ci > 0));
            let is_code_id = tok.starts_with('#')
                || (tok.chars().any(|c| c.is_ascii_alphabetic())
                    && tok.chars().any(|c| c.is_ascii_digit()))
                || (prev_is_id_noun && tok.chars().any(|c| c.is_ascii_digit()));
            let is_unit_symbol = crate::quantity::parse_unit_id(&low, None)
                != crate::quantity::UnitId::Dimensionless;
            if is_code_id
                || (!is_unit_symbol && has_upper_mid && !STOPWORDS_EN_PT.contains(&low.as_str()))
            {
                out.push(low.clone());
            }
        }
        prev_low = low;
    }
    out
}

fn has_antonym_pair(p_stems: &[String], h_stems: &[String]) -> bool {
    let p_set: HashSet<&str> = p_stems.iter().map(String::as_str).collect();
    let h_set: HashSet<&str> = h_stems.iter().map(String::as_str).collect();
    has_antonym_pair_sets(&p_set, &h_set)
}

fn has_antonym_pair_sets(p_set: &HashSet<&str>, h_set: &HashSet<&str>) -> bool {
    for &ps in p_set {
        if let Some(root) = ps.strip_suffix("-free") {
            let rs = stem_content_en_pt(root);
            if h_set.contains(rs.as_str()) {
                return true;
            }
        }
    }
    for &hs in h_set {
        if let Some(root) = hs.strip_suffix("-free") {
            let rs = stem_content_en_pt(root);
            if p_set.contains(rs.as_str()) {
                return true;
            }
        }
    }
    for (sa, sb) in stemmed_antonyms() {
        if (p_set.contains(sa.as_str()) && h_set.contains(sb.as_str()))
            || (p_set.contains(sb.as_str()) && h_set.contains(sa.as_str()))
        {
            return true;
        }
    }
    false
}

/// Sibling scope-slot noun conflict detector (`card` vs `account`, `primary` vs `backup`,
/// `shipping` vs `billing`, `staging` vs `production`) so a negated clause about entity B does
/// not invert or refute an assertion about entity A.
fn has_topic_entity_conflict(clause: &str, hypothesis: &str) -> bool {
    let c_words = tokenize_folded_words(clause);
    let h_words = tokenize_folded_words(hypothesis);
    const SIBLING_SLOTS: &[&[&str]] = &[
        &["card", "cartao", "cartoes", "debit", "credit"],
        &["account", "conta", "contas", "wallet", "carteira"],
        &["primary", "principal", "main"],
        &["backup", "replica", "secondary", "secundario", "reserva"],
        &["staging", "sandbox", "homologacao", "test", "testing"],
        &["production", "prod", "producao", "live"],
        &["billing", "cobranca", "faturamento"],
        &["shipping", "delivery", "entrega", "mailing"],
        &["internal", "interno", "interna"],
        &[
            "external", "externo", "externa", "public", "publico", "publica",
        ],
    ];
    let slot_groups: &[(&[usize], &[usize])] = &[
        (&[0], &[1]),
        (&[2], &[3]),
        (&[4], &[5]),
        (&[6], &[7]),
        (&[8], &[9]),
    ];
    let has_slot = |ws: &[String], group_idx: usize| -> bool {
        SIBLING_SLOTS[group_idx]
            .iter()
            .any(|slot| ws.iter().any(|word| word.as_str() == *slot))
    };
    for (ga, gb) in slot_groups {
        let h_a = ga.iter().any(|&i| has_slot(&h_words, i));
        let h_b = gb.iter().any(|&i| has_slot(&h_words, i));
        let c_a = ga.iter().any(|&i| has_slot(&c_words, i));
        let c_b = gb.iter().any(|&i| has_slot(&c_words, i));
        if (h_a && !h_b && c_b && !c_a) || (h_b && !h_a && c_a && !c_b) {
            return true;
        }
    }
    false
}

pub(crate) fn has_scoped_entity_conflict(clause: &str, hypothesis: &str) -> bool {
    if has_topic_entity_conflict(clause, hypothesis) {
        return true;
    }
    has_scoped_entity_conflict_entities(clause, hypothesis)
}

fn has_scoped_entity_conflict_entities(clause: &str, hypothesis: &str) -> bool {
    let h_ents = extract_named_entities(hypothesis);
    let c_ents = extract_named_entities(clause);
    let h_scoped: Vec<(&str, &str)> = h_ents.iter().filter_map(|e| e.split_once(':')).collect();
    let c_scoped: Vec<(&str, &str)> = c_ents.iter().filter_map(|e| e.split_once(':')).collect();
    !h_scoped.is_empty()
        && !c_scoped.is_empty()
        && h_scoped.iter().any(|(hp, hi)| {
            c_scoped.iter().any(|(cp, ci)| cp == hp && ci != hi)
                && !c_scoped.iter().any(|(cp, ci)| cp == hp && ci == hi)
        })
}

/// Extract canonical 12-dim structural reasoning vector shared between `Noul` and `semantic_v93`.
pub fn extract_pair_structural_features(
    premise: &str,
    hypothesis: &str,
) -> [f64; NUM_STRUCTURAL_REL_FEATURES] {
    let mut f = [0.0f64; NUM_STRUCTURAL_REL_FEATURES];
    #[cfg(feature = "research-decision-stage-profile")]
    let stage_split = crate::decision_stage_profile::span("struct_split");
    let clauses = split_clauses(premise);
    #[cfg(feature = "research-decision-stage-profile")]
    drop(stage_split);
    let h_neg = analyze_clause_negation(hypothesis);
    let h_stems = content_stems(hypothesis);
    let h_set: HashSet<&str> = h_stems.iter().map(String::as_str).collect();

    let mut active_clauses: Vec<&ClauseSpan> = clauses.iter().filter(|c| !c.superseded).collect();
    if active_clauses.is_empty() && !clauses.is_empty() {
        active_clauses.push(&clauses[clauses.len() - 1]);
    }
    let clause_texts: Vec<std::borrow::Cow<'_, str>> = active_clauses
        .iter()
        .map(|clause| clause.inference_text())
        .collect();
    let topic_conflicts: Vec<bool> = clause_texts
        .iter()
        .map(|text| has_topic_entity_conflict(text.as_ref(), hypothesis))
        .collect();
    let scoped_conflicts: Vec<bool> = clause_texts
        .iter()
        .enumerate()
        .map(|(index, text)| {
            topic_conflicts[index] || has_scoped_entity_conflict_entities(text.as_ref(), hypothesis)
        })
        .collect();

    let mut best_recall = 0.0f64;
    let mut best_clause_neg_xor = false;
    let mut any_antonym = false;
    let mut any_factual_overlap = false;
    let mut any_nonfactual_overlap = false;
    let mut any_corr_overlap = false;
    let mut best_bigram = 0.0f64;
    let h_bi: Vec<(&str, &str)> = h_stems
        .windows(2)
        .map(|w| (w[0].as_str(), w[1].as_str()))
        .collect();

    #[cfg(feature = "research-decision-stage-profile")]
    let stage_loop = crate::decision_stage_profile::span("struct_clause_loop");
    for (clause_index, cl) in active_clauses.iter().enumerate() {
        if topic_conflicts[clause_index] {
            continue;
        }
        let resolved = clause_texts[clause_index].as_ref();
        let p_stems = content_stems(resolved);
        let p_set: HashSet<&str> = p_stems.iter().map(String::as_str).collect();
        let hits = h_set.intersection(&p_set).count();
        let recall = if h_set.is_empty() {
            0.0
        } else {
            hits as f64 / h_set.len() as f64
        };
        if recall > best_recall {
            best_recall = recall;
            best_clause_neg_xor = cl.negated_polarity != h_neg;
        }
        if recall > 0.25 {
            if cl.is_factual {
                any_factual_overlap = true;
                if cl.is_correction {
                    any_corr_overlap = true;
                }
            } else {
                any_nonfactual_overlap = true;
            }
        }
        if has_antonym_pair_sets(&p_set, &h_set) {
            any_antonym = true;
        }
        if p_stems.len() >= 2 && h_stems.len() >= 2 {
            let p_bi: HashSet<(&str, &str)> = p_stems
                .windows(2)
                .map(|w| (w[0].as_str(), w[1].as_str()))
                .collect();
            let b_hits = h_bi.iter().filter(|b| p_bi.contains(*b)).count();
            let br = b_hits as f64 / h_bi.len() as f64;
            if br > best_bigram {
                best_bigram = br;
            }
        }
    }

    #[cfg(feature = "research-decision-stage-profile")]
    drop(stage_loop);
    let role_swap = {
        #[cfg(feature = "research-decision-stage-profile")]
        let _stage = crate::decision_stage_profile::span("struct_role_swap");
        clause_texts
            .iter()
            .any(|text| detect_role_swap(text.as_ref(), hypothesis))
    };
    #[cfg(feature = "research-decision-stage-profile")]
    let stage_quantities = crate::decision_stage_profile::span("struct_quantities");
    let (qty_ent, qty_con) = compare_quantities(
        &active_clauses
            .iter()
            .enumerate()
            .filter(|(index, _)| !scoped_conflicts[*index])
            .map(|(index, _)| clause_texts[index].as_ref())
            .collect::<Vec<_>>()
            .join(". "),
        hypothesis,
    );
    #[cfg(feature = "research-decision-stage-profile")]
    drop(stage_quantities);
    #[cfg(feature = "research-decision-stage-profile")]
    let stage_entities = crate::decision_stage_profile::span("struct_entities");

    let p_all_words: HashSet<String> = clause_texts
        .iter()
        .flat_map(|text| tokenize_folded_words(text.as_ref()))
        .collect();
    let p_entities: HashSet<String> = clause_texts
        .iter()
        .flat_map(|text| extract_named_entities(text.as_ref()))
        .collect();
    let h_entities = extract_named_entities(hypothesis);
    #[cfg(feature = "research-decision-stage-profile")]
    drop(stage_entities);
    let h_scoped: Vec<(&str, &str)> = h_entities
        .iter()
        .filter_map(|e| e.split_once(':'))
        .collect();
    let p_scoped: Vec<(&str, &str)> = p_entities
        .iter()
        .filter_map(|e| e.split_once(':'))
        .collect();
    let scoped_id_conflict = !h_scoped.is_empty()
        && !p_scoped.is_empty()
        && h_scoped.iter().any(|(hp, hi)| {
            p_scoped.iter().any(|(pp, pi)| pp == hp && pi != hi)
                && !p_scoped.iter().any(|(pp, pi)| pp == hp && pi == hi)
        });
    let named_entity_disjoint = scoped_id_conflict
        || (!role_swap
            && !h_entities.is_empty()
            && !p_entities.is_empty()
            && h_entities
                .iter()
                .all(|e| !p_entities.contains(e) && !p_all_words.contains(e)));
    let topic_disjoint =
        !active_clauses.is_empty() && topic_conflicts.iter().all(|&conflict| conflict);
    let entity_disjoint = named_entity_disjoint || topic_disjoint;

    // Temporal conflict: explicit deadline / before-after inversion.
    #[cfg(feature = "research-decision-stage-profile")]
    let stage_temp = crate::decision_stage_profile::span("struct_temporal");
    let p_fold = active_clauses
        .iter()
        .map(|c| c.folded.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let h_fold = fold_ascii_lower(hypothesis);
    let temp_conflict = ((p_fold.contains("after ")
        || p_fold.contains("depois ")
        || p_fold.contains("expired")
        || p_fold.contains("expirado"))
        && (h_fold.contains("before ")
            || h_fold.contains("antes ")
            || h_fold.contains("within deadline")
            || h_fold.contains("no prazo")))
        || ((p_fold.contains("before ") || p_fold.contains("antes "))
            && (h_fold.contains("after ")
                || h_fold.contains("depois ")
                || h_fold.contains("missed deadline")
                || h_fold.contains("atras")));
    #[cfg(feature = "research-decision-stage-profile")]
    drop(stage_temp);

    f[0] = if role_swap { 1.0 } else { 0.0 };
    f[1] = if best_clause_neg_xor && best_recall >= 0.34 {
        1.0
    } else {
        0.0
    };
    f[2] = if any_antonym { 1.0 } else { 0.0 };
    f[3] = if qty_ent && !qty_con { 1.0 } else { 0.0 };
    f[4] = if qty_con { 1.0 } else { 0.0 };
    f[5] = if !any_factual_overlap && any_nonfactual_overlap {
        1.0
    } else {
        0.0
    };
    f[6] = if entity_disjoint { 1.0 } else { 0.0 };
    f[7] = best_recall;
    f[8] = (1.0 - best_recall).clamp(0.0, 1.0);
    f[9] = best_bigram;
    f[10] = if temp_conflict { 1.0 } else { 0.0 };
    f[11] = if any_corr_overlap { 1.0 } else { 0.0 };
    f
}

fn decide_profile(
    probs: [f64; 3],
    has_conflict: bool,
    force_unknown: bool,
    conflict_kind: ConflictKind,
    prof: &NoulCalibrationProfile,
) -> NoulOperatingDecision {
    let [pe, pc, pn] = probs;
    let mut ranked = [(0, pe), (1, pc), (2, pn)];
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top_p = ranked[0].1;
    let margin = (ranked[0].1 - ranked[1].1).max(0.0);

    if has_conflict {
        let conf = (pe.min(pc) * 1.4).clamp(0.55, 0.99);
        return NoulOperatingDecision {
            state: NoulDecisionState::ConflictingEvidence,
            decided: false,
            confidence: conf,
            margin,
            reason: format!("conflicting_evidence_{}", conflict_kind.as_str()),
        };
    }
    if force_unknown {
        return NoulOperatingDecision {
            state: NoulDecisionState::Unknown,
            decided: false,
            confidence: pn.max(0.65).clamp(0.0, 0.99),
            margin,
            reason: "epistemic_uncertainty_or_conditional".to_string(),
        };
    }

    if ranked[0].0 == 0 && pe >= prof.accept_entail_threshold && margin >= prof.min_margin {
        NoulOperatingDecision {
            state: NoulDecisionState::True,
            decided: true,
            confidence: pe,
            margin,
            reason: "entailed".to_string(),
        }
    } else if ranked[0].0 == 1
        && pc >= prof.accept_contradict_threshold
        && margin >= prof.min_margin
    {
        NoulOperatingDecision {
            state: NoulDecisionState::False,
            decided: true,
            confidence: pc,
            margin,
            reason: "contradicted".to_string(),
        }
    } else {
        NoulOperatingDecision {
            state: NoulDecisionState::Unknown,
            decided: false,
            confidence: pn.max(top_p),
            margin,
            reason: "insufficient_evidence".to_string(),
        }
    }
}

/// Evaluate canonical 4-state Noul proposition using clause decomposition,
/// structured symbolic guards, and the V9.3 pure-Rust neural sequence + cross-attention encoder.
pub fn evaluate_noul_v93(
    raw_state: &str,
    proposition: &str,
    repr: Option<&SemanticCompilerModel>,
    profile: Option<&NoulCalibrationProfile>,
) -> NoulV93Outcome {
    evaluate_noul_v93_scoped(raw_state, proposition, repr, profile, None)
}

/// Epoch-isolated variant of [`evaluate_noul_v93`] binding semantic cache lookups to `epoch`.
pub fn evaluate_noul_v93_scoped(
    raw_state: &str,
    proposition: &str,
    repr: Option<&SemanticCompilerModel>,
    profile: Option<&NoulCalibrationProfile>,
    epoch: Option<&DecisionCacheEpoch>,
) -> NoulV93Outcome {
    evaluate_noul_with_role_scope(&[raw_state], proposition, repr, profile, epoch, false)
}

/// Evaluate independent evidence records in an open world: a detected reverse
/// action is not proof of either polarity of the queried action. Keep the
/// historical single-event evaluator available for its registered benchmarks.
pub fn evaluate_noul_open_world_scoped(
    raw_state: &str,
    proposition: &str,
    repr: Option<&SemanticCompilerModel>,
    profile: Option<&NoulCalibrationProfile>,
    epoch: Option<&DecisionCacheEpoch>,
) -> NoulV93Outcome {
    evaluate_noul_open_world_records_scoped(&[raw_state], proposition, repr, profile, epoch)
}

/// Evaluate independent evidence records without granting a record discourse
/// authority over another. Record boundaries are structural, not delimiters
/// embedded in untrusted text. Explicit facts still participate in joint votes
/// and typed quantitative comparisons.
pub fn evaluate_noul_open_world_records_scoped(
    records: &[&str],
    proposition: &str,
    repr: Option<&SemanticCompilerModel>,
    profile: Option<&NoulCalibrationProfile>,
    epoch: Option<&DecisionCacheEpoch>,
) -> NoulV93Outcome {
    #[cfg(feature = "research-decision-stage-profile")]
    let _stage = crate::decision_stage_profile::span("noul_inference");
    evaluate_noul_with_role_scope(records, proposition, repr, profile, epoch, true)
}

fn evaluate_noul_with_role_scope(
    records: &[&str],
    proposition: &str,
    repr: Option<&SemanticCompilerModel>,
    profile: Option<&NoulCalibrationProfile>,
    epoch: Option<&DecisionCacheEpoch>,
    open_world: bool,
) -> NoulV93Outcome {
    let raw_state = records.first().copied().unwrap_or_default();
    // A complete bounded symbolic proof is not a neural prediction.
    // Keep its joint source excerpt and apply the existing operating profiles.
    if open_world && !records.is_empty() {
        #[cfg(feature = "research-decision-stage-profile")]
        let _stage_symbolic = crate::decision_stage_profile::span("noul_symbolic");
        use crate::noul_evidence::BinaryConstraintResult;
        let independent = records.len() > 1;
        if records
            .iter()
            .any(|r| crate::noul_evidence::document_property_conflict(r, proposition))
        {
            let probs = [0.5, 0.5, 0.0];
            let default = NoulCalibrationProfile::default();
            let balanced = decide_profile(
                probs,
                true,
                false,
                ConflictKind::Polarity,
                profile.unwrap_or(&default),
            );
            let conservative = decide_profile(
                probs,
                true,
                false,
                ConflictKind::Polarity,
                &NoulCalibrationProfile::conservative(),
            );
            return NoulV93Outcome {
                state: balanced.state,
                relation: "NEUTRAL".into(),
                relation_probs: probs,
                confidence: balanced.confidence,
                decided: false,
                conflict_kind: ConflictKind::Polarity,
                reason: "typed_document_property_conflict".into(),
                balanced,
                conservative,
                evidence_items: Vec::new(),
                joint_conflict_records: Vec::new(),
                used_neural_encoder: false,
                action_authorized: false,
            };
        }
        let atomic_conflict = if independent {
            crate::noul_evidence::atomic_denial_records_conflict(records, proposition)
        } else {
            crate::noul_evidence::atomic_denial_conflict(raw_state, proposition)
        };
        if let Some(evidence) = atomic_conflict {
            let probs = [0.5, 0.5, 0.0];
            let default = NoulCalibrationProfile::default();
            let balanced = decide_profile(
                probs,
                true,
                false,
                ConflictKind::Polarity,
                profile.unwrap_or(&default),
            );
            let conservative = decide_profile(
                probs,
                true,
                false,
                ConflictKind::Polarity,
                &NoulCalibrationProfile::conservative(),
            );
            return NoulV93Outcome {
                state: balanced.state,
                relation: "NEUTRAL".to_string(),
                relation_probs: probs,
                confidence: balanced.confidence,
                decided: false,
                conflict_kind: ConflictKind::Polarity,
                reason: if independent {
                    "atomic_denial_records_conflict"
                } else {
                    "atomic_denial_conflict"
                }
                .to_string(),
                balanced,
                conservative,
                evidence_items: evidence
                    .into_iter()
                    .enumerate()
                    .map(|(index, evidence)| NoulEvidenceSlot {
                        clause_idx: index,
                        text: evidence.text.to_string(),
                        source: EvidenceSourceTag::Authoritative,
                        negated_polarity: evidence.negated,
                        superseded_by_correction: false,
                        entail_score: if evidence.supports { 1.0 } else { 0.0 },
                        contradict_score: if evidence.supports { 0.0 } else { 1.0 },
                        neutral_score: 0.0,
                        conflict_kind: ConflictKind::Polarity,
                    })
                    .collect(),
                joint_conflict_records: Vec::new(),
                used_neural_encoder: false,
                action_authorized: false,
            };
        }
        let symbolic = crate::noul_evidence::compound_binary_records_result(records, proposition)
            .map(|result| match result {
                BinaryConstraintResult::Entailed(true) => (
                    [1.0, 0.0, 0.0],
                    false,
                    if independent {
                        "cross_record_binary_entailment"
                    } else {
                        "compound_binary_entailment"
                    },
                ),
                BinaryConstraintResult::Entailed(false) => (
                    [0.0, 1.0, 0.0],
                    false,
                    if independent {
                        "cross_record_binary_entailment"
                    } else {
                        "compound_binary_entailment"
                    },
                ),
                BinaryConstraintResult::Inconsistent => {
                    ([0.0, 0.0, 1.0], true, "compound_binary_inconsistent")
                }
                BinaryConstraintResult::Undetermined => {
                    ([0.0, 0.0, 1.0], true, "compound_binary_undetermined")
                }
                BinaryConstraintResult::BudgetExhausted => {
                    ([0.0, 0.0, 1.0], true, "compound_binary_budget_exhausted")
                }
            })
            .or_else(|| {
                if !independent {
                    if let Some(verdict) = crate::noul_evidence::atomic_numeric_interval_relation(
                        raw_state,
                        proposition,
                    ) {
                        return Some(match verdict {
                            QuantitativeVerdict::True => {
                                ([1.0, 0.0, 0.0], false, "natural_measurement_relation")
                            }
                            QuantitativeVerdict::False => {
                                ([0.0, 1.0, 0.0], false, "natural_measurement_relation")
                            }
                            _ => ([0.0, 0.0, 1.0], true, "natural_measurement_unresolved"),
                        });
                    }
                }
                if !independent {
                    if let Some((entailed, _)) =
                        crate::noul_evidence::atomic_certificate_status_relation(
                            raw_state,
                            proposition,
                        )
                    {
                        return Some((
                            if entailed {
                                [1.0, 0.0, 0.0]
                            } else {
                                [0.0, 1.0, 0.0]
                            },
                            false,
                            "atomic_certificate_status_relation",
                        ));
                    }
                    if let Some((entailed, _)) =
                        crate::noul_evidence::atomic_device_origin_relation(raw_state, proposition)
                    {
                        return Some((
                            if entailed {
                                [1.0, 0.0, 0.0]
                            } else {
                                [0.0, 1.0, 0.0]
                            },
                            false,
                            "atomic_device_origin_relation",
                        ));
                    }
                    if let Some((entailed, _)) =
                        crate::noul_evidence::atomic_beneficiary_recurrence_relation(
                            raw_state,
                            proposition,
                        )
                    {
                        return Some((
                            if entailed {
                                [1.0, 0.0, 0.0]
                            } else {
                                [0.0, 1.0, 0.0]
                            },
                            false,
                            "atomic_beneficiary_recurrence_relation",
                        ));
                    }
                    if let Some((entailed, _)) =
                        crate::noul_evidence::atomic_duplicate_settlement_relation(
                            raw_state,
                            proposition,
                        )
                    {
                        return Some((
                            if entailed {
                                [1.0, 0.0, 0.0]
                            } else {
                                [0.0, 1.0, 0.0]
                            },
                            false,
                            "atomic_duplicate_settlement_relation",
                        ));
                    }
                    if let Some((entailed, _)) =
                        crate::noul_evidence::atomic_renewal_termination_relation(
                            raw_state,
                            proposition,
                        )
                    {
                        return Some((
                            if entailed {
                                [1.0, 0.0, 0.0]
                            } else {
                                [0.0, 1.0, 0.0]
                            },
                            false,
                            "atomic_renewal_termination_relation",
                        ));
                    }
                }
                if !independent && exact_reporting_act(raw_state, proposition) {
                    return Some(([1.0, 0.0, 0.0], false, "exact_reporting_act_identity"));
                }
                if !independent {
                    if let Some((entailed, negated)) =
                        crate::noul_evidence::atomic_irregular_action_relation(
                            raw_state,
                            proposition,
                        )
                    {
                        return Some((
                            if entailed {
                                [1.0, 0.0, 0.0]
                            } else {
                                [0.0, 1.0, 0.0]
                            },
                            false,
                            if !entailed && negated {
                                "atomic_irregular_past_denial"
                            } else {
                                "atomic_irregular_action_relation"
                            },
                        ));
                    }
                }
                if !independent
                    && crate::noul_evidence::atomic_quantified_object_denial(raw_state, proposition)
                {
                    return Some(([0.0, 1.0, 0.0], false, "atomic_quantified_object_denial"));
                }
                if !independent
                    && crate::noul_evidence::atomic_event_class_denial(raw_state, proposition)
                {
                    return Some(([0.0, 1.0, 0.0], false, "atomic_event_class_denial"));
                }
                if !independent
                    && crate::noul_evidence::atomic_binary_negated_opposite(raw_state, proposition)
                {
                    return Some(([1.0, 0.0, 0.0], false, "atomic_binary_negated_opposite"));
                }
                if crate::noul_evidence::partial_binary_inconsistency(records, proposition) {
                    return Some(([0.0, 0.0, 1.0], true, "partial_binary_inconsistency"));
                }
                if crate::noul_evidence::grouped_binary_fallback_blocked(records, proposition) {
                    return Some(([0.0, 0.0, 1.0], true, "grouped_binary_scope_unverified"));
                }
                if independent {
                    return None;
                }
                crate::noul_evidence::binary_disjunction_elimination(raw_state, proposition).map(
                    |entailed| {
                        (
                            if entailed {
                                [1.0, 0.0, 0.0]
                            } else {
                                [0.0, 1.0, 0.0]
                            },
                            false,
                            "binary_disjunction_elimination",
                        )
                    },
                )
            });
        if let Some((probs, force_unknown, reason)) = symbolic {
            let default = NoulCalibrationProfile::default();
            let mut balanced = decide_profile(
                probs,
                false,
                force_unknown,
                ConflictKind::None,
                profile.unwrap_or(&default),
            );
            let mut conservative = decide_profile(
                probs,
                false,
                force_unknown,
                ConflictKind::None,
                &NoulCalibrationProfile::conservative(),
            );
            if balanced.decided || force_unknown {
                balanced.reason = reason.to_string();
            }
            if conservative.decided || force_unknown {
                conservative.reason = reason.to_string();
            }
            return NoulV93Outcome {
                state: balanced.state,
                relation: match balanced.state {
                    NoulDecisionState::True => "ENTAILMENT",
                    NoulDecisionState::False => "CONTRADICTION",
                    _ => "NEUTRAL",
                }
                .to_string(),
                relation_probs: probs,
                confidence: balanced.confidence,
                decided: balanced.decided,
                conflict_kind: ConflictKind::None,
                reason: balanced.reason.clone(),
                balanced,
                conservative,
                evidence_items: records
                    .iter()
                    .enumerate()
                    .map(|(index, record)| NoulEvidenceSlot {
                        clause_idx: index,
                        text: if independent {
                            (*record).to_string()
                        } else {
                            record.trim().to_string()
                        },
                        source: if reason == "exact_reporting_act_identity" {
                            EvidenceSourceTag::ReportedClaim
                        } else {
                            EvidenceSourceTag::Authoritative
                        },
                        negated_polarity: matches!(
                            reason,
                            "atomic_irregular_past_denial"
                                | "atomic_quantified_object_denial"
                                | "atomic_event_class_denial"
                        ) || (reason == "atomic_irregular_action_relation"
                            && record.contains(" not ")),
                        superseded_by_correction: false,
                        // A premise is not independently an entailment of the
                        // joint query. Preserve record boundaries without votes.
                        entail_score: if independent { 0.0 } else { probs[0] },
                        contradict_score: if independent { 0.0 } else { probs[1] },
                        neutral_score: if independent { 1.0 } else { probs[2] },
                        conflict_kind: ConflictKind::None,
                    })
                    .collect(),
                joint_conflict_records: if independent && reason == "compound_binary_inconsistent" {
                    crate::noul_evidence::binary_conflict_record_indices(records, proposition)
                } else {
                    Vec::new()
                },
                used_neural_encoder: false,
                action_authorized: false,
            };
        }
    }
    #[cfg(feature = "research-decision-stage-profile")]
    let stage_prep = crate::decision_stage_profile::span("noul_clause_prep");
    let query_window = if open_world {
        crate::noul_evidence::explicit_state_query_window(proposition)
    } else {
        None
    };
    let mut clauses = Vec::new();
    let mut record_indices = Vec::new();
    for (record_index, record) in records.iter().enumerate() {
        for mut clause in split_clauses_for_window(record, query_window) {
            clause.index = clauses.len();
            clauses.push(clause);
            record_indices.push(record_index);
        }
    }
    let prop_decl = normalize_question_to_statement(proposition);
    let current_content =
        query_window.and_then(|_| crate::noul_evidence::current_binary_state_content(&prop_decl));
    let structural_proposition = current_content.as_deref().unwrap_or(proposition);
    let h_stems: HashSet<String> = content_stems(current_content.as_deref().unwrap_or(&prop_decl))
        .into_iter()
        .collect();
    let h_neg = analyze_clause_negation(proposition);

    let reverse_context = |cl: &ClauseSpan| {
        if !open_world || cl.superseded {
            return false;
        }
        let text = cl.inference_text();
        let inner = if cl.source == EvidenceSourceTag::ReportedClaim {
            strip_reporting_prefix(&text)
        } else {
            text.into_owned()
        };
        detect_role_swap(&inner, &prop_decl)
    };
    // Role-direction extraction is deterministic for the original clause and
    // proposition. Reuse the exact result across the quantitative and voting
    // passes, without substituting pronoun-resolved text or changing scope.
    let reverse_contexts: Vec<bool> = clauses.iter().map(reverse_context).collect();
    let has_reverse_context = reverse_contexts.iter().any(|&reversed| reversed);

    // Preserve the legacy single-event role-swap contract, but when the state
    // explicitly addresses the queried direction, an additional reverse action
    // cannot establish a contradiction about that direction. Only complete
    // short frames qualify; distinct event qualifiers must not be erased.
    let direct_frame = simple_role_frame(&prop_decl).filter(|claim| {
        clauses.iter().any(|cl| {
            cl.is_factual
                && !cl.superseded
                && simple_role_frame(&cl.inference_text())
                    .is_some_and(|fact| same_simple_role_frame(&fact, claim))
        })
    });

    // Open-world evidence uses the same bounded pronoun binding as citations.
    // Keep the original clause in audit slots, and never let an unresolved
    // reference enter numeric, structural, neural or union evidence.
    let mut pronoun_context = crate::noul_evidence::StatePronounContext::default();
    let mut previous_record = None;
    let (inference_texts, unresolved_pronouns): (Vec<_>, Vec<_>) = clauses
        .iter()
        .enumerate()
        .map(|(idx, cl)| {
            let original = cl.inference_text();
            if open_world {
                if previous_record != Some(record_indices[idx]) {
                    pronoun_context = crate::noul_evidence::StatePronounContext::default();
                    previous_record = Some(record_indices[idx]);
                }
                if let Some(resolved) = pronoun_context.observe(&original) {
                    return (std::borrow::Cow::Owned(resolved), false);
                }
                let unresolved = crate::noul_evidence::starts_state_pronoun(&original);
                (original, unresolved)
            } else {
                (original, false)
            }
        })
        .unzip();

    let time_blocked: Vec<bool> = inference_texts
        .iter()
        .map(|text| {
            query_window
                .is_some_and(|window| !crate::noul_evidence::state_time_matches(text, window))
        })
        .collect();
    let action_scope_blocked: Vec<bool> = inference_texts
        .iter()
        .map(|text| {
            open_world && crate::noul_evidence::portuguese_action_scope_unverified(text, &prop_decl)
        })
        .collect();

    // Also compute multi-clause in-premise bound check (ceiling vs actual across separate clauses)
    let joined_active = clauses
        .iter()
        .enumerate()
        .filter(|(idx, c)| {
            !c.superseded
                && !time_blocked[*idx]
                && !unresolved_pronouns[*idx]
                && !action_scope_blocked[*idx]
                && !reverse_contexts[*idx]
                && !matches!(
                    c.source,
                    EvidenceSourceTag::Hedged | EvidenceSourceTag::ConditionalHypothetical
                )
                && !has_scoped_entity_conflict(&inference_texts[*idx], proposition)
        })
        .map(|(idx, _)| inference_texts[idx].as_ref())
        .collect::<Vec<_>>()
        .join(". ");
    let joint_quant = evaluate_quantitative_entailment(&joined_active, &prop_decl);
    let (joint_qty_ent, joint_qty_con) = (joint_quant.entail_flag, joint_quant.contradict_flag);
    #[cfg(feature = "research-decision-stage-profile")]
    drop(stage_prep);

    let is_v96 =
        repr.is_some_and(|m| m.spec.repr_version >= crate::semantic_v95::REPR_VERSION_V9_6);
    let neural_per_clause: Vec<[f64; 3]> = repr
        .and_then(|m| {
            if m.spec.repr_version >= crate::semantic_v95::REPR_VERSION_V9_5 && m.spec.v95.is_some()
            {
                let texts: Vec<&str> = if is_v96
                    && records.len() == 1
                    && clauses.len() == 1
                    && clauses[0].is_factual
                    && !raw_state.trim_start().starts_with('{')
                {
                    vec![raw_state.trim()]
                } else {
                    inference_texts.iter().map(|c| c.as_ref()).collect()
                };
                let prop_nn = prop_decl.as_str();
                Some(crate::semantic_v95::predict_noul_relations_v95_scoped(
                    m, epoch, &texts, prop_nn,
                ))
            } else if m.spec.v93.is_some() {
                let texts: Vec<&str> = inference_texts.iter().map(|c| c.as_ref()).collect();
                Some(crate::semantic_v93::predict_clause_relations_batch(
                    m, &texts, &prop_decl,
                ))
            } else {
                None
            }
        })
        .unwrap_or_default();
    let used_neural = !neural_per_clause.is_empty();

    let mut slots = Vec::with_capacity(clauses.len());
    let mut detected_conflict = ConflictKind::None;

    struct ClauseVoteTmp {
        idx: usize,
        is_factual: bool,
        is_reported: bool,
        entity_blocked: bool,
        overlap: usize,
        has_struct_link: bool,
        has_struct_conflict: bool,
        best_recall: f64,
        has_antonym: bool,
        neg_match_h: bool,
        pe: f64,
        pc: f64,
        ck: ConflictKind,
    }
    let mut tmps = Vec::with_capacity(clauses.len());
    let mut antecedent_stems: HashSet<String> = HashSet::new();
    let mut record_factual_stems: Vec<HashSet<String>> = vec![HashSet::new(); records.len()];
    let mut any_entity_mismatch = false;
    let mut any_entity_match = false;
    let mut max_matching_factual_overlap = 0usize;
    let mut max_nonfactual_overlap = 0usize;

    #[cfg(feature = "research-decision-stage-profile")]
    let stage_loop = crate::decision_stage_profile::span("noul_clause_loop");
    for (idx, cl) in clauses.iter().enumerate() {
        let resolved = &inference_texts[idx];
        let c_words = tokenize_folded_words(resolved);
        let c_stems: HashSet<String> = content_stems(resolved).into_iter().collect();
        let has_pronoun_anaphora = c_words.iter().any(|w| {
            matches!(
                w.as_str(),
                "it" | "they" | "them" | "this" | "ele" | "ela" | "isso"
            )
        });

        if cl.superseded {
            antecedent_stems.extend(c_stems);
            slots.push(NoulEvidenceSlot {
                clause_idx: cl.index,
                text: cl.text.clone(),
                source: cl.source,
                negated_polarity: cl.negated_polarity,
                superseded_by_correction: true,
                entail_score: 0.0,
                contradict_score: 0.0,
                neutral_score: 1.0,
                conflict_kind: ConflictKind::None,
            });
            continue;
        }

        // For ReportedClaim ("carrier says X" / "cliente confirma Y"), compute structural match
        // against the attributed inner proposition cleanly alongside neural logits.
        let inner_text = if cl.source == EvidenceSourceTag::ReportedClaim {
            strip_reporting_prefix(resolved)
        } else {
            resolved.to_string()
        };
        if time_blocked[idx]
            || unresolved_pronouns[idx]
            || action_scope_blocked[idx]
            // Complete binary assertions about other subjects/properties do
            // not vote, even if their state words or polarity overlap.
            || (open_world
                && crate::noul_evidence::binary_state_scope_matches(&inner_text, &prop_decl)
                    == Some(false))
            || reverse_contexts[idx]
            || direct_frame.as_ref().is_some_and(|claim| {
                simple_role_frame(&inner_text).is_some_and(|fact| {
                    fact.rel_stem == claim.rel_stem
                        && fact.actor == claim.patient
                        && fact.patient == claim.actor
                        && detect_role_swap(&inner_text, &prop_decl)
                })
            })
        {
            // Retain the source excerpt for audit but exclude it from votes and
            // cross-clause coreference/union support for the queried direction.
            slots.push(NoulEvidenceSlot {
                clause_idx: cl.index,
                text: cl.text.clone(),
                source: cl.source,
                negated_polarity: cl.negated_polarity,
                superseded_by_correction: false,
                entail_score: 0.0,
                contradict_score: 0.0,
                neutral_score: 1.0,
                conflict_kind: ConflictKind::None,
            });
            continue;
        }
        let sf = {
            #[cfg(feature = "research-decision-stage-profile")]
            let _stage_sf = crate::decision_stage_profile::span("noul_structural_features");
            extract_pair_structural_features(&inner_text, structural_proposition)
        };
        let inner_stems: HashSet<String> = content_stems(&inner_text).into_iter().collect();
        let mut effective_stems = inner_stems.clone();
        if !open_world && has_pronoun_anaphora && cl.is_factual {
            for st in &antecedent_stems {
                if h_stems.contains(st) {
                    effective_stems.insert(st.clone());
                }
            }
        }
        let overlap = effective_stems.intersection(&h_stems).count();
        let eff_recall = if h_stems.is_empty() {
            sf[7]
        } else {
            (overlap as f64 / h_stems.len() as f64).max(sf[7])
        };
        let cl_neg = if cl.source == EvidenceSourceTag::ReportedClaim {
            analyze_clause_negation(&inner_text)
        } else {
            cl.negated_polarity
        };

        let [mut pe, mut pc, mut pn] = if used_neural {
            neural_per_clause[idx]
        } else {
            let base_e = (0.15 + 0.68 * eff_recall + 0.15 * sf[9] + 0.25 * sf[3]).clamp(0.02, 0.94);
            let base_c =
                (0.05 + 0.55 * (sf[0] + sf[1] + sf[2] + sf[4] + sf[10]).min(1.5)).clamp(0.02, 0.95);
            let base_n =
                (0.35 + 0.55 * (1.0 - eff_recall).clamp(0.0, 1.0) + 0.45 * sf[5]).clamp(0.02, 0.96);
            let s = base_e + base_c + base_n;
            [base_e / s, base_c / s, base_n / s]
        };

        let cl_entity_blocked = sf[6] > 0.5;
        let has_struct_conflict = sf[0] > 0.5
            || sf[1] > 0.5
            || (sf[2] > 0.5 && h_neg == cl_neg)
            || sf[4] > 0.5
            || sf[10] > 0.5;
        let has_struct_link = sf[3] > 0.5 || has_struct_conflict;

        let mut ck = ConflictKind::None;
        if sf[0] > 0.5 {
            pc = pc.max(0.88);
            pe *= 0.20;
            pn *= 0.35;
            ck = ConflictKind::RoleSwap;
        } else if sf[4] > 0.5 {
            pc = pc.max(0.86);
            pe *= 0.20;
            pn *= 0.35;
            ck = ConflictKind::Quantity;
        } else if sf[10] > 0.5 {
            pc = pc.max(0.82);
            pe *= 0.25;
            pn *= 0.35;
            ck = ConflictKind::Temporal;
        } else if sf[3] > 0.5 && sf[1] < 0.5 {
            pe = pe.max(0.85);
            pc *= 0.20;
            pn *= 0.35;
        } else if sf[1] > 0.5 {
            pc = pc.max(0.78);
            pe *= 0.25;
            pn *= 0.35;
            ck = ConflictKind::Polarity;
        } else if sf[2] > 0.5 && h_neg == cl_neg {
            pc = pc.max(0.76);
            pe *= 0.25;
            pn *= 0.35;
            ck = ConflictKind::Polarity;
        } else if cl.is_factual
            && !cl_entity_blocked
            && !matches!(
                cl.source,
                EvidenceSourceTag::ConditionalHypothetical | EvidenceSourceTag::Hedged
            )
            && cl_neg == h_neg
            && ((!used_neural && sf[7] >= 0.80 && sf[9] >= 0.45)
                || (used_neural && sf[7] >= 0.95 && sf[9] >= 0.60))
        {
            // Protect unambiguous high-recall structural matches (JSON or prose) from spurious neural contradiction flips.
            pe = pe.max(0.82);
            pc = pc.min(0.12);
        }

        if cl_entity_blocked {
            any_entity_mismatch = true;
            pn = pn.max(0.84);
            pe *= 0.25;
            if ck == ConflictKind::None {
                ck = ConflictKind::EntityMismatch;
            }
        } else if cl.is_factual && overlap >= 1 {
            any_entity_match = true;
            if overlap > max_matching_factual_overlap {
                max_matching_factual_overlap = overlap;
            }
            record_factual_stems[record_indices[idx]].extend(effective_stems.iter().cloned());
        } else if overlap > max_nonfactual_overlap {
            max_nonfactual_overlap = overlap;
        }

        if matches!(
            cl.source,
            EvidenceSourceTag::ConditionalHypothetical
                | EvidenceSourceTag::Hedged
                | EvidenceSourceTag::Interrogative
        ) {
            pn = pn.max(0.78);
            pe *= 0.30;
            pc *= 0.30;
            if ck == ConflictKind::None {
                ck = ConflictKind::Modality;
            }
        }

        let norm = (pe + pc + pn).max(1e-9);
        pe /= norm;
        pc /= norm;
        pn /= norm;

        if ck != ConflictKind::None && detected_conflict == ConflictKind::None {
            detected_conflict = ck;
        }

        antecedent_stems.extend(c_stems);
        tmps.push(ClauseVoteTmp {
            idx,
            is_factual: cl.is_factual,
            is_reported: cl.source == EvidenceSourceTag::ReportedClaim,
            entity_blocked: cl_entity_blocked,
            overlap,
            has_struct_link,
            has_struct_conflict,
            best_recall: eff_recall,
            has_antonym: sf[2] > 0.5,
            neg_match_h: cl_neg == h_neg,
            pe,
            pc,
            ck,
        });

        slots.push(NoulEvidenceSlot {
            clause_idx: cl.index,
            text: cl.text.clone(),
            source: cl.source,
            negated_polarity: cl.negated_polarity,
            superseded_by_correction: false,
            entail_score: pe,
            contradict_score: pc,
            neutral_score: pn,
            conflict_kind: ck,
        });
    }

    #[cfg(feature = "research-decision-stage-profile")]
    drop(stage_loop);

    // Pass 2: aggregate support/contradiction cleanly with topic-relevance gating so orthogonal clauses
    // cannot inject fake `CONFLICTING_EVIDENCE`, while attributed/quantity conflicts always trigger.
    let mut best_ent = 0.0f64;
    let mut best_con = 0.0f64;
    let mut best_matching_recall = 0.0f64;
    let mut factual_support_clauses = Vec::new();
    let mut factual_contra_clauses = Vec::new();
    let mut reported_support = false;
    let mut reported_contra = false;

    for t in &tmps {
        if t.entity_blocked {
            continue;
        }
        let topic_relevant = t.overlap >= 1
            || t.has_struct_link
            || (max_matching_factual_overlap == 0
                && t.pe.max(t.pc) >= 0.72
                && (t.pe - t.pc).abs() >= 0.35);
        if !topic_relevant {
            continue;
        }
        if t.best_recall > best_matching_recall {
            best_matching_recall = t.best_recall;
        }
        if t.is_factual {
            if t.pe > best_ent {
                best_ent = t.pe;
            }
            if t.pc > best_con {
                best_con = t.pc;
            }
            if (t.pe > t.pc
                && (t.pe >= 0.39
                    || (t.best_recall >= 0.60 && !t.has_struct_conflict && t.neg_match_h)))
                || (!t.has_struct_conflict
                    && !t.has_antonym
                    && t.neg_match_h
                    && t.overlap >= 3
                    && t.best_recall >= 0.45)
            {
                factual_support_clauses.push((t.idx, t.pe.max(0.42)));
            }
            if t.pc > t.pe && (t.pc >= 0.39 || t.has_struct_conflict) {
                factual_contra_clauses.push((t.idx, t.pc, t.ck));
            }
        } else if t.is_reported {
            let inner_sup = (t.best_recall >= 0.55 && !t.has_struct_conflict && t.neg_match_h)
                || (t.pe > t.pc && t.pe >= 0.42);
            let inner_con = t.has_struct_conflict
                || (t.has_antonym && t.neg_match_h)
                || (t.pc > t.pe && t.pc >= 0.42);
            if inner_sup {
                reported_support = true;
            }
            if inner_con {
                reported_contra = true;
            }
        }
    }

    // A union of words in unrelated records is not a discourse proof. A
    // single record may still supply the existing multi-clause support.
    let union_all_covered = !h_stems.is_empty()
        && record_factual_stems
            .iter()
            .any(|stems| h_stems.is_subset(stems));
    if union_all_covered
        && factual_contra_clauses.is_empty()
        && best_matching_recall >= 0.45
        && (!used_neural || (best_ent >= 0.44 && best_con < 0.35))
    {
        best_ent = best_ent.max(0.76);
        best_con = best_con.min(0.18);
    }

    // Use typed quantitative consistency: never treat policy bounds vs observed readings,
    // percentage transitions, or distinct entity accounts as an internal source conflict.
    let qty_internal_conflict = match joint_quant.verdict {
        QuantitativeVerdict::ConflictingEvidence => true,
        QuantitativeVerdict::True | QuantitativeVerdict::False | QuantitativeVerdict::Unknown => {
            false
        }
        QuantitativeVerdict::NotApplicable => has_genuine_quantity_conflict(&joined_active),
    };
    let quant_force_unknown =
        !qty_internal_conflict && matches!(joint_quant.verdict, QuantitativeVerdict::Unknown);

    let has_clause_polarity_neg = tmps.iter().any(|t| {
        t.is_factual
            && !t.entity_blocked
            && t.overlap >= 1
            && !t.neg_match_h
            && t.has_struct_conflict
    });
    if !qty_internal_conflict {
        if joint_quant.verdict == QuantitativeVerdict::True
            && (!has_clause_polarity_neg || joint_quant.reason != "typed_quantity_comparison")
        {
            best_ent = best_ent.max(0.95);
            best_con *= 0.12;
        } else if joint_quant.verdict == QuantitativeVerdict::False {
            best_con = best_con.max(0.95);
            best_ent *= 0.12;
            detected_conflict = ConflictKind::Quantity;
        } else if quant_force_unknown {
            best_ent = best_ent.min(0.25);
            best_con = best_con.min(0.25);
        }
    }

    let any_struct_conflict = tmps
        .iter()
        .any(|t| !t.entity_blocked && (t.has_struct_conflict || t.has_antonym));
    if !joint_qty_ent
        && !joint_qty_con
        && !quant_force_unknown
        && h_stems.len() >= 3
        && best_matching_recall < 0.50
        && !union_all_covered
        && !any_struct_conflict
        && max_matching_factual_overlap > 0
    {
        let single_stem_ent_cap = if max_matching_factual_overlap == 1 {
            0.985
        } else if used_neural {
            0.86
        } else {
            0.88
        };
        let neural_threshold = if used_neural { 0.86 } else { 0.88 };
        let neural_margin_ok = !used_neural || (best_ent - best_con).abs() >= 0.55;
        if best_ent < single_stem_ent_cap || !neural_margin_ok {
            best_ent = best_ent.min(0.45);
        }
        if best_con < neural_threshold || !neural_margin_ok {
            best_con = best_con.min(0.45);
        }
    }

    let quant_resolved_cleanly = !qty_internal_conflict
        && matches!(
            joint_quant.verdict,
            QuantitativeVerdict::True | QuantitativeVerdict::False | QuantitativeVerdict::Unknown
        );
    let clause_pair_conflict = !quant_resolved_cleanly
        && factual_support_clauses
            .iter()
            .any(|&(si, _)| factual_contra_clauses.iter().any(|&(ci, _, _)| ci != si));
    let reported_vs_factual_conflict = (reported_support && !factual_contra_clauses.is_empty())
        || (reported_contra && !factual_support_clauses.is_empty())
        || (reported_support && reported_contra);

    let has_conflict =
        qty_internal_conflict || clause_pair_conflict || reported_vs_factual_conflict;
    if qty_internal_conflict {
        detected_conflict = ConflictKind::Quantity;
    } else if clause_pair_conflict || reported_vs_factual_conflict {
        detected_conflict = ConflictKind::Polarity;
    }

    let entity_blocked = any_entity_mismatch && !any_entity_match;
    let force_unknown = !has_conflict
        && (quant_force_unknown
            || entity_blocked
            || (has_reverse_context && best_ent == 0.0 && best_con == 0.0)
            || (time_blocked.iter().any(|blocked| *blocked) && best_ent == 0.0 && best_con == 0.0)
            || (unresolved_pronouns.iter().any(|unresolved| *unresolved)
                && best_ent == 0.0
                && best_con == 0.0)
            || (max_matching_factual_overlap == 0 && max_nonfactual_overlap > 0));

    if best_ent == 0.0
        && best_con == 0.0
        && is_v96
        && records.len() == 1
        && !force_unknown
        && !has_conflict
        && clauses.len() > 1
        && clauses
            .iter()
            .filter(|c| !c.superseded)
            .all(|c| c.is_factual)
        && !raw_state.trim_start().starts_with('{')
    {
        if let Some(m) = repr {
            if let Some(&[wpe, wpc, _wpn]) = crate::semantic_v95::predict_noul_relations_v95_scoped(
                m,
                epoch,
                &[raw_state.trim()],
                prop_decl.as_str(),
            )
            .first()
            {
                if wpe.max(wpc) >= 0.72 && (wpe - wpc).abs() >= 0.35 {
                    best_ent = wpe;
                    best_con = wpc;
                }
            }
        }
    }

    // Aggregate clean 3-way distribution across active factual clauses (or NEUTRAL prior when none match).
    let (agg_pe, agg_pc, agg_pn) = if best_ent == 0.0 && best_con == 0.0 {
        if has_conflict || reported_support || reported_contra {
            if let Some(first) = slots.first() {
                (
                    first.entail_score,
                    first.contradict_score,
                    first.neutral_score,
                )
            } else {
                (0.05, 0.05, 0.90)
            }
        } else {
            (0.05, 0.05, 0.90)
        }
    } else if best_ent >= best_con {
        let rem = (1.0 - best_ent).clamp(0.0, 1.0);
        let pc_adj = best_con.min(rem * 0.45);
        let pn_adj = (rem - pc_adj).max(0.0);
        (best_ent, pc_adj, pn_adj)
    } else {
        let rem = (1.0 - best_con).clamp(0.0, 1.0);
        let pe_adj = best_ent.min(rem * 0.45);
        let pn_adj = (rem - pe_adj).max(0.0);
        (pe_adj, best_con, pn_adj)
    };
    let s = (agg_pe + agg_pc + agg_pn).max(1e-9);
    let probs = [agg_pe / s, agg_pc / s, agg_pn / s];

    let default_bal = NoulCalibrationProfile::default();
    let active_prof = profile.unwrap_or(&default_bal);
    let cons_prof = NoulCalibrationProfile::conservative();

    let balanced = decide_profile(
        probs,
        has_conflict,
        force_unknown,
        detected_conflict,
        active_prof,
    );
    let conservative = decide_profile(
        probs,
        has_conflict,
        force_unknown,
        detected_conflict,
        &cons_prof,
    );

    let rel_str = match balanced.state {
        NoulDecisionState::True => "ENTAILMENT",
        NoulDecisionState::False => "CONTRADICTION",
        NoulDecisionState::Unknown => "NEUTRAL",
        NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
    }
    .to_string();

    NoulV93Outcome {
        state: balanced.state,
        relation: rel_str,
        relation_probs: probs,
        confidence: balanced.confidence,
        decided: balanced.decided,
        conflict_kind: detected_conflict,
        reason: balanced.reason.clone(),
        balanced,
        conservative,
        evidence_items: slots,
        joint_conflict_records: Vec::new(),
        used_neural_encoder: used_neural,
        action_authorized: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bilingual_negation_and_negative_concord() {
        assert!(analyze_clause_negation(
            "Nao existe nenhum bloqueio na conta"
        ));
        assert!(analyze_clause_negation("The invoice has not been paid"));
        assert!(!analyze_clause_negation(
            "It is not impossible to recover the key"
        ));
        assert!(!analyze_clause_negation(
            "Nao e impossivel aprovar o reembolso"
        ));
    }

    #[test]
    fn independent_conflict_diagnostics_preserve_record_boundaries() {
        for (records, claim, expected) in [
            (
                vec![
                    "The card 101 is active or valid.",
                    "The card 101 is inactive.",
                    "The card 101 is invalid.",
                    "The terminal 202 is active.",
                ],
                "The card 101 is open",
                vec![0, 1, 2],
            ),
            (
                vec![
                    "The card 101 is active or valid.",
                    "The terminal 202 is active.",
                    "The terminal 202 is inactive.",
                ],
                "The card 101 is active",
                vec![1, 2],
            ),
            (
                vec![
                    "The card 101 is active or valid.",
                    "The terminal 202 is active. The terminal 202 is inactive.",
                ],
                "The card 101 is active",
                vec![1],
            ),
            (
                vec![
                    "O cartão 101 está ativo ou válido.",
                    "O cartão 101 está inativo.",
                    "O cartão 101 está inválido.",
                    "O terminal 202 está aberto.",
                ],
                "O cartão 101 está aberto",
                vec![0, 1, 2],
            ),
            (
                vec![
                    "The card 101 is active or valid.",
                    "The card 101 is inactive.",
                    "The card 102 is invalid.",
                ],
                "The card 101 is open",
                vec![],
            ),
            (
                vec![
                    "The card 101 is active or valid.",
                    "The card 101 is inactive.",
                    "The card 101 might be invalid.",
                ],
                "The card 101 is open",
                vec![],
            ),
        ] {
            let expected_text: std::collections::BTreeSet<_> =
                expected.iter().map(|&i| records[i]).collect();
            for order in [records.clone(), records.into_iter().rev().collect()] {
                let result =
                    evaluate_noul_open_world_records_scoped(&order, claim, None, None, None);
                let actual: std::collections::BTreeSet<_> = result
                    .joint_conflict_records
                    .iter()
                    .map(|&i| order[i])
                    .collect();
                assert_eq!(actual, expected_text, "{order:?}: {result:?}");
                if !expected.is_empty() {
                    assert_eq!(result.state, NoulDecisionState::Unknown);
                    assert_eq!(result.reason, "compound_binary_inconsistent");
                    assert!(result
                        .evidence_items
                        .iter()
                        .all(|item| item.entail_score == 0.0 && item.contradict_score == 0.0));
                }
                assert!(!result.action_authorized);
            }
        }
    }

    #[test]
    fn mixed_unparsed_context_cannot_mask_a_binary_inconsistent_subset() {
        for (records, claim) in [
            (
                [
                    "The card 101 is active.",
                    "The card 101 is inactive or valid.",
                    "The card 101 is invalid.",
                    "The service desk handles customer requests.",
                ],
                "The card 101 is active",
            ),
            (
                [
                    "O cartão 101 está ativo.",
                    "O cartão 101 está inativo ou válido.",
                    "O cartão 101 está inválido.",
                    "A equipe atende solicitações.",
                ],
                "O cartão 101 está ativo",
            ),
        ] {
            for order in [records, [records[3], records[2], records[0], records[1]]] {
                let out = evaluate_noul_open_world_records_scoped(&order, claim, None, None, None);
                assert_eq!(out.state, NoulDecisionState::Unknown, "{order:?}: {out:?}");
                assert_eq!(out.reason, "partial_binary_inconsistency");
                assert!(out.joint_conflict_records.is_empty() && !out.action_authorized);
            }
        }
    }

    #[test]
    fn unsupported_context_does_not_turn_grouped_alternatives_into_facts() {
        for (formula, claim) in [
            ("The card 101 is active or valid.", "The card 101 is active"),
            (
                "O cartão 101 está ativo ou válido.",
                "O cartão 101 está ativo",
            ),
            (
                "(The card 101 is active and valid) or (The terminal 202 is active).",
                "The card 101 is active",
            ),
            (
                "(The card 101 is active) or (The terminal 202 is active).",
                "The card 101 is active",
            ),
            (
                "(O cartão 101 está ativo e válido) ou (O terminal 202 está ativo).",
                "O cartão 101 está ativo",
            ),
            (
                "not (The card 101 is active and valid).",
                "The card 101 is inactive",
            ),
        ] {
            let noise = "The service desk handles customer requests.";
            for records in [vec![formula, noise], vec![noise, formula]] {
                let out =
                    evaluate_noul_open_world_records_scoped(&records, claim, None, None, None);
                assert_eq!(
                    out.state,
                    NoulDecisionState::Unknown,
                    "{records:?} / {claim}: {out:?}"
                );
                assert!(!out.action_authorized);
            }
            let combined = format!("{formula} {noise}");
            let out =
                evaluate_noul_open_world_records_scoped(&[&combined], claim, None, None, None);
            assert_eq!(
                out.state,
                NoulDecisionState::Unknown,
                "{combined} / {claim}: {out:?}"
            );
        }
    }

    #[test]
    fn independent_records_prove_only_explicitly_identified_binary_formulas() {
        for (records, claim, expected) in [
            (
                vec![
                    "The card 101 is active or valid.",
                    "The card 101 is invalid.",
                ],
                "The card 101 is active",
                NoulDecisionState::True,
            ),
            (
                vec![
                    "The card 101 is active or valid.",
                    "The card 101 is invalid.",
                ],
                "The card 101 is inactive",
                NoulDecisionState::False,
            ),
            (
                vec!["The card 101 is active.", "The card 101 is valid."],
                "The card 101 is active and valid",
                NoulDecisionState::True,
            ),
            (
                vec![
                    "The card 101 is active or valid.",
                    "The card 102 is invalid.",
                ],
                "The card 101 is active",
                NoulDecisionState::Unknown,
            ),
            (
                vec![
                    "O cartão 101 está ativo ou válido.",
                    "O cartão 101 está inválido.",
                ],
                "O cartão 101 está ativo",
                NoulDecisionState::True,
            ),
            (
                vec![
                    "The card 101 is active or valid.",
                    "The card 101 is invalid.",
                    "The card 101 is valid.",
                ],
                "The card 101 is active",
                NoulDecisionState::Unknown,
            ),
            (
                vec![
                    "The card 101 is active or valid.",
                    "The card 101 might be invalid.",
                ],
                "The card 101 is active",
                NoulDecisionState::Unknown,
            ),
            (
                vec!["The card 101 is active or valid.", "It is invalid."],
                "The card 101 is active",
                NoulDecisionState::Unknown,
            ),
            (
                vec!["The card is active or valid.", "The card is invalid."],
                "The card is active",
                NoulDecisionState::Unknown,
            ),
            (
                vec![
                    "(The card 101 is active and valid) or (The terminal 102 is active).",
                    "The terminal 102 is inactive.",
                ],
                "The card 101 is valid",
                NoulDecisionState::True,
            ),
        ] {
            for order in [records.clone(), records.into_iter().rev().collect()] {
                let result =
                    evaluate_noul_open_world_records_scoped(&order, claim, None, None, None);
                assert_eq!(result.state, expected, "{order:?} / {claim}: {result:?}");
                assert!(!result.action_authorized);
                if result.decided {
                    assert_eq!(result.reason, "cross_record_binary_entailment");
                    assert_eq!(result.evidence_items.len(), order.len());
                    for (index, item) in result.evidence_items.iter().enumerate() {
                        assert_eq!(item.clause_idx, index);
                        assert_eq!(item.text, order[index]);
                        assert_eq!(item.entail_score, 0.0);
                        assert_eq!(item.contradict_score, 0.0);
                    }
                }
            }
        }
    }

    #[test]
    fn independent_records_do_not_share_pronouns_or_correction_authority() {
        for (records, claim, expected) in [
            (
                vec!["The card is active.", "It is locked."],
                "The card is locked",
                NoulDecisionState::Unknown,
            ),
            (
                vec!["The card is locked.", "Correction: the card is not locked."],
                "The card is locked",
                NoulDecisionState::ConflictingEvidence,
            ),
            (
                vec!["The card is active. It is locked."],
                "The card is locked",
                NoulDecisionState::True,
            ),
            (
                vec!["The card is locked. Correction: the card is not locked."],
                "The card is locked",
                NoulDecisionState::False,
            ),
            (
                vec!["The card is locked.", "The card is not locked."],
                "The card is locked",
                NoulDecisionState::ConflictingEvidence,
            ),
        ] {
            let result = evaluate_noul_open_world_records_scoped(&records, claim, None, None, None);
            assert_eq!(result.state, expected, "{records:?}: {result:?}");
            let reversed: Vec<_> = records.iter().rev().copied().collect();
            let reverse_result =
                evaluate_noul_open_world_records_scoped(&reversed, claim, None, None, None);
            assert_eq!(
                reverse_result.state, expected,
                "{reversed:?}: {reverse_result:?}"
            );
            assert!(!result.action_authorized && !reverse_result.action_authorized);
            for (idx, slot) in result.evidence_items.iter().enumerate() {
                assert_eq!(slot.clause_idx, idx);
            }
            if records.len() > 1 {
                assert!(result
                    .evidence_items
                    .iter()
                    .all(|slot| !slot.superseded_by_correction));
            }
        }
        let empty =
            evaluate_noul_open_world_records_scoped(&[], "The card is locked", None, None, None);
        assert_eq!(empty.state, NoulDecisionState::Unknown);
        assert!(empty.evidence_items.is_empty());
    }

    #[test]
    fn open_world_pronouns_do_not_import_all_previous_entities() {
        for (state, claim, expected) in [
            (
                "It is locked.",
                "The card is locked",
                NoulDecisionState::Unknown,
            ),
            (
                "The card is active. The account is active. It is locked.",
                "The card is locked",
                NoulDecisionState::Unknown,
            ),
            (
                "The card is active. The account is active. It is locked.",
                "The account is locked",
                NoulDecisionState::Unknown,
            ),
            (
                "The account is active. It is locked.",
                "The account is locked",
                NoulDecisionState::True,
            ),
            (
                "Is the card active? It is locked.",
                "The card is locked",
                NoulDecisionState::Unknown,
            ),
            (
                "The card is active. It is not locked.",
                "The card is locked",
                NoulDecisionState::False,
            ),
            (
                "The card is active. It is locked.",
                "The card is locked",
                NoulDecisionState::True,
            ),
        ] {
            let result = evaluate_noul_open_world_scoped(state, claim, None, None, None);
            assert_eq!(result.state, expected, "{state} / {claim}: {result:?}");
        }
    }

    #[test]
    fn open_world_role_scope_preserves_both_truth_and_uncertainty() {
        for (state, claim, expected) in [
            (
                "Alice paid Bob.",
                "Bob paid Alice",
                NoulDecisionState::Unknown,
            ),
            (
                "Alice paid Bob.",
                "Did Bob pay Alice?",
                NoulDecisionState::Unknown,
            ),
            (
                "Alice paid Bob.",
                "Bob did not pay Alice",
                NoulDecisionState::Unknown,
            ),
            (
                "Ana pagou Carlos.",
                "Carlos pagou Ana",
                NoulDecisionState::Unknown,
            ),
            (
                "Bob was paid by Alice.",
                "Alice was paid by Bob",
                NoulDecisionState::Unknown,
            ),
            (
                "Alice paid Bob. The door is open.",
                "Bob paid Alice",
                NoulDecisionState::Unknown,
            ),
            (
                "Alice paid Bob. Bob paid Alice.",
                "Bob paid Alice",
                NoulDecisionState::True,
            ),
            (
                "Alice paid Bob. Bob did not pay Alice.",
                "Bob paid Alice",
                NoulDecisionState::False,
            ),
            (
                "Alice paid Bob. Bob paid Alice. Bob did not pay Alice.",
                "Bob paid Alice",
                NoulDecisionState::ConflictingEvidence,
            ),
            ("Alice met Bob.", "Bob met Alice", NoulDecisionState::True),
        ] {
            let result = evaluate_noul_open_world_scoped(state, claim, None, None, None);
            assert_eq!(result.state, expected, "{state} / {claim}: {result:?}");
            assert!(!result.action_authorized);
            if expected == NoulDecisionState::Unknown {
                assert!(!result.decided);
                assert!(
                    result.relation_probs[2]
                        > result.relation_probs[0].max(result.relation_probs[1])
                );
                assert_eq!(result.evidence_items[0].neutral_score, 1.0);
            }
        }
        let historical = evaluate_noul_v93("Alice paid Bob.", "Bob paid Alice", None, None);
        assert_eq!(historical.state, NoulDecisionState::False);
        assert_eq!(historical.conflict_kind, ConflictKind::RoleSwap);
    }

    #[test]
    fn reciprocal_actions_do_not_create_a_false_conflict() {
        let profile = NoulCalibrationProfile::conservative();
        for (state, claim, expected) in [
            (
                "Alice paid Bob. Bob paid Alice.",
                "Bob paid Alice",
                NoulDecisionState::True,
            ),
            (
                "Bob paid Alice. Alice paid Bob.",
                "Bob paid Alice",
                NoulDecisionState::True,
            ),
            (
                "Alice paid Bob. Bob did not pay Alice.",
                "Bob paid Alice",
                NoulDecisionState::False,
            ),
            (
                "Alice paid Bob. Bob paid Alice. Bob did not pay Alice.",
                "Bob paid Alice",
                NoulDecisionState::ConflictingEvidence,
            ),
        ] {
            let result = evaluate_noul_v93(state, claim, None, Some(&profile));
            assert_eq!(result.state, expected, "{state}: {result:?}");
        }
    }

    #[test]
    fn symmetric_meeting_is_not_a_role_contradiction() {
        assert!(!detect_role_swap("Alice met Bob", "Bob met Alice"));
        let result = evaluate_noul_v93("Alice met Bob.", "Bob met Alice", None, None);
        assert_eq!(result.state, NoulDecisionState::True, "{result:?}");
    }

    #[test]
    fn role_swap_requires_same_relation_and_exact_participants() {
        for (premise, hypothesis) in [
            ("Alice paid Bob", "Bob paid Alice"),
            ("Bob was paid by Alice", "Alice was paid by Bob"),
            ("Ana transferiu para Carlos", "Carlos transferiu para Ana"),
        ] {
            assert!(
                detect_role_swap(premise, hypothesis),
                "{premise} / {hypothesis}"
            );
        }
        for (premise, hypothesis) in [
            ("Alice paid Bob", "Bob hired Alice"),
            ("Alice paid Bob", "Bob paid Alicea"),
            ("Ann paid Bob", "Bob paid Anna"),
            ("Ana transferiu para Carlos", "Carlos pagou Ana"),
            ("Alice paid Bob", "Bob was paid by Alice"),
        ] {
            assert!(
                !detect_role_swap(premise, hypothesis),
                "{premise} / {hypothesis}"
            );
        }
    }

    #[test]
    fn test_role_swap_en_and_pt() {
        assert!(detect_role_swap("Alice paid Bob", "Bob paid Alice"));
        assert!(detect_role_swap(
            "Ana transferiu para Carlos",
            "Carlos transferiu para Ana"
        ));
        assert!(!detect_role_swap("Alice paid Bob", "Alice paid Bob"));
    }

    #[test]
    fn multiword_negation_cues_are_counted_once() {
        for (text, negated) in [
            ("The payment was not at all recorded", true),
            ("The card is no longer active", true),
            ("The card is by no means active", true),
            ("O pagamento não mais consta no sistema", true),
            ("O pagamento foi de jeito nenhum registrado", true),
            ("O pagamento de modo algum foi registrado", true),
            ("The payment was recorded", false),
            ("O pagamento consta no sistema", false),
        ] {
            assert_eq!(analyze_clause_negation(text), negated, "{text}");
        }
    }

    #[test]
    fn additive_focus_does_not_reverse_observed_polarity() {
        for (text, negated) in [
            ("The payment was not only recorded but also verified", false),
            ("The payment was not only recorded", false),
            (
                "O pagamento não apenas foi registrado, mas também verificado",
                false,
            ),
            ("O pagamento não foi registrado no sistema", true),
            ("O pagamento foi registrado no sistema", false),
            ("No payment was recorded", true),
            ("The payment was not recorded", true),
            ("The payment was not just yet recorded", true),
        ] {
            assert_eq!(analyze_clause_negation(text), negated, "{text}");
        }
    }

    #[test]
    fn open_world_negated_binary_opposites_preserve_truth() {
        for (state, claim) in [
            ("The door 73 is not open.", "The door 73 is closed"),
            ("The door 73 is closed.", "The door 73 is not open"),
            ("A porta 83 não está offline.", "A porta 83 está online"),
            ("A porta 83 está online.", "A porta 83 não está offline"),
            (
                "The terminal 19 is not disabled.",
                "The terminal 19 is enabled",
            ),
            ("O cartão 24 não está inválido.", "O cartão 24 está válido"),
        ] {
            let answer = evaluate_noul_open_world_scoped(state, claim, None, None, None);
            assert_eq!(
                answer.state,
                NoulDecisionState::True,
                "{state} / {claim}: {answer:?}"
            );
            assert_eq!(answer.reason, "atomic_binary_negated_opposite");
            assert!(!answer.action_authorized);
        }
        for (state, claim) in [
            ("The door 74 is not open", "The door 73 is closed"),
            ("The door 73 is not open", "The door 73 is not closed"),
            ("The door 73 is not open", "The door 73 is locked"),
            ("The door 73 is not open?", "The door 73 is closed"),
            ("The door 73 may not be open", "The door 73 is closed"),
            ("The door 73 is not open today", "The door 73 is closed"),
            (
                "The door 73 is not open. The door 73 is open.",
                "The door 73 is closed",
            ),
            ("The door 73 is not open or closed", "The door 73 is closed"),
            ("If the door 73 is not open", "The door 73 is closed"),
            ("\"The door 73 is not open\"", "The door 73 is closed"),
        ] {
            assert!(
                !crate::noul_evidence::atomic_binary_negated_opposite(state, claim),
                "{state} / {claim}"
            );
            let answer = evaluate_noul_open_world_scoped(state, claim, None, None, None);
            assert_ne!(answer.reason, "atomic_binary_negated_opposite");
        }
    }

    #[test]
    fn open_world_additive_focus_preserves_positive_and_negative_evidence() {
        for (state, claim, expected) in [
            (
                "The payment was not only recorded but also verified.",
                "The payment was recorded",
                NoulDecisionState::True,
            ),
            (
                "The payment was not only recorded but also verified.",
                "The payment was not recorded",
                NoulDecisionState::False,
            ),
            (
                "O pagamento no sistema foi registrado.",
                "O pagamento foi registrado",
                NoulDecisionState::True,
            ),
            (
                "O pagamento não foi registrado no sistema.",
                "O pagamento foi registrado no sistema",
                NoulDecisionState::False,
            ),
            (
                "No payment was recorded.",
                "The payment was recorded",
                NoulDecisionState::False,
            ),
        ] {
            let result = evaluate_noul_open_world_scoped(state, claim, None, None, None);
            assert_eq!(result.state, expected, "{state} / {claim}: {result:?}");
            assert!(!result.action_authorized);
        }
    }

    #[test]
    fn open_world_explicit_state_time_is_not_document_order() {
        for (records, claim, expected) in [
            (
                vec!["The card was locked yesterday."],
                "The card is locked now",
                NoulDecisionState::Unknown,
            ),
            (
                vec!["The card was locked last week."],
                "The card was locked yesterday",
                NoulDecisionState::Unknown,
            ),
            (
                vec!["The card was locked yesterday. The card is not locked today."],
                "The card was locked yesterday",
                NoulDecisionState::True,
            ),
            (
                vec![
                    "The card was locked yesterday.",
                    "The card is not locked today.",
                ],
                "The card is locked today",
                NoulDecisionState::False,
            ),
            (
                vec!["O cartão estava bloqueado ontem."],
                "O cartão está bloqueado hoje",
                NoulDecisionState::Unknown,
            ),
            (
                vec!["The card is locked."],
                "The card is locked now",
                NoulDecisionState::True,
            ),
        ] {
            for order in [records.clone(), records.into_iter().rev().collect()] {
                let result =
                    evaluate_noul_open_world_records_scoped(&order, claim, None, None, None);
                assert_eq!(result.state, expected, "{order:?} / {claim}: {result:?}");
                assert!(!result.action_authorized);
            }
        }
    }

    #[test]
    fn quantitative_time_scope_preserves_current_and_historical_answers() {
        for (records, claim, expected) in [
            (
                vec!["Yesterday account 101 balance was $180."],
                "Account 101 balance currently exceeds $150",
                NoulDecisionState::Unknown,
            ),
            (
                vec![
                    "Yesterday account 101 balance was $180.",
                    "Currently account 101 balance is $120.",
                ],
                "Account 101 balance exceeds $150",
                NoulDecisionState::False,
            ),
            (
                vec![
                    "Yesterday account 101 balance was $180.",
                    "Currently account 101 balance is $120.",
                ],
                "Yesterday account 101 balance exceeded $150",
                NoulDecisionState::True,
            ),
            (
                vec!["Last week account 101 balance was $180."],
                "Yesterday account 101 balance exceeded $150",
                NoulDecisionState::Unknown,
            ),
            (
                vec![
                    "Yesterday account 101 limit was $100.",
                    "Currently account 101 balance is $180.",
                ],
                "Account 101 currently exceeds the limit",
                NoulDecisionState::Unknown,
            ),
            (
                vec![
                    "Currently account 101 limit is $100.",
                    "Currently account 101 balance is $180.",
                ],
                "Account 101 currently exceeds the limit",
                NoulDecisionState::True,
            ),
        ] {
            for order in [records.clone(), records.into_iter().rev().collect()] {
                let result =
                    evaluate_noul_open_world_records_scoped(&order, claim, None, None, None);
                assert_eq!(result.state, expected, "{order:?} | {claim}: {result:?}");
                assert!(!result.action_authorized);
            }
        }
    }

    #[test]
    fn independent_atomic_denials_preserve_exact_conflict_polarity() {
        for (claim, denial) in [
            (
                "The librarian lent the astronomy book",
                "The librarian did not lend the astronomy book.",
            ),
            (
                "The courier sent the parcels",
                "The courier did not send any parcels.",
            ),
            (
                "A arquiteta revisou o projeto",
                "A arquiteta não revisou nenhum projeto.",
            ),
        ] {
            let support = format!("{claim}.");
            for records in [[support.as_str(), denial], [denial, support.as_str()]] {
                let result =
                    evaluate_noul_open_world_records_scoped(&records, claim, None, None, None);
                assert_eq!(
                    result.state,
                    NoulDecisionState::ConflictingEvidence,
                    "{records:?}: {result:?}"
                );
                assert!(!result.decided && !result.action_authorized);
                assert_eq!(result.evidence_items.len(), 2);
                for (slot, record) in result.evidence_items.iter().zip(records) {
                    assert_eq!(
                        slot.text.trim_end_matches('.'),
                        record.trim_end_matches('.')
                    );
                    if record == denial {
                        assert_eq!(slot.contradict_score, 1.0, "{slot:?}");
                    } else {
                        assert_eq!(slot.entail_score, 1.0, "{slot:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn repeated_atomic_assertions_cannot_hide_a_denial_conflict() {
        for (claim, denial) in [
            (
                "The librarian lent the astronomy book",
                "The librarian did not lend the astronomy book",
            ),
            (
                "The courier sent the parcels",
                "The courier did not send any parcels",
            ),
            (
                "A arquiteta revisou o projeto",
                "A arquiteta não revisou nenhum projeto",
            ),
        ] {
            for record in [
                format!("{claim}. {claim}. {denial}."),
                format!("{denial}. {claim}. {denial}."),
                format!("{claim}. {denial}. {claim}."),
            ] {
                let evidence = crate::noul_evidence::analyze(&record, claim);
                assert_eq!(
                    evidence.outcome().0,
                    "conflicting",
                    "{record}: {evidence:?}"
                );
                let result = evaluate_noul_open_world_scoped(&record, claim, None, None, None);
                assert_eq!(
                    result.state,
                    NoulDecisionState::ConflictingEvidence,
                    "{record}: {result:?}"
                );
                assert!(!result.decided && !result.action_authorized);
                assert!(!result.used_neural_encoder);
                assert_eq!(result.evidence_items.len(), 3);
                for (i, (slot, sentence)) in result
                    .evidence_items
                    .iter()
                    .zip(record.trim_end_matches('.').split(". "))
                    .enumerate()
                {
                    assert_eq!(slot.clause_idx, i);
                    assert_eq!(slot.text, sentence);
                    assert_eq!(slot.negated_polarity, sentence == denial);
                }
            }
            let boundary = format!("{}{denial}.", format!("{claim}. ").repeat(31));
            assert_eq!(
                crate::noul_evidence::atomic_denial_conflict(&boundary, claim)
                    .unwrap()
                    .len(),
                32
            );
            let overflow = format!("{claim}. {boundary}");
            assert!(crate::noul_evidence::atomic_denial_conflict(&overflow, claim).is_none());
            let contextual = format!("{claim}. {denial}. This is hypothetical.");
            assert!(crate::noul_evidence::atomic_denial_conflict(&contextual, claim).is_none());
            assert!(crate::noul_evidence::atomic_denial_conflict(
                &format!("{claim}. {claim}."),
                claim
            )
            .is_none());
        }
    }

    #[test]
    fn explicit_denial_and_restated_claim_conflict_within_one_record() {
        for (claim, denial) in [
            (
                "The librarian lent the astronomy book",
                "The librarian did not lend the astronomy book",
            ),
            (
                "The courier sent the parcels",
                "The courier did not send any parcels",
            ),
            (
                "A arquiteta revisou o projeto",
                "A arquiteta não revisou nenhum projeto",
            ),
        ] {
            for record in [format!("{claim}. {denial}."), format!("{denial}. {claim}.")] {
                let evidence = crate::noul_evidence::analyze(&record, claim);
                assert_eq!(
                    evidence.outcome().0,
                    "conflicting",
                    "{record}: {evidence:?}"
                );
                let result = evaluate_noul_open_world_scoped(&record, claim, None, None, None);
                assert_eq!(
                    result.state,
                    NoulDecisionState::ConflictingEvidence,
                    "{record}: {result:?}"
                );
                assert!(!result.decided && !result.action_authorized);
                assert!(!result.used_neural_encoder);
                assert_eq!(result.evidence_items.len(), 2);
                assert!(result
                    .evidence_items
                    .iter()
                    .any(|item| item.text == claim && item.entail_score == 1.0));
                assert!(result
                    .evidence_items
                    .iter()
                    .any(|item| item.text == denial && item.contradict_score == 1.0));
            }
        }
        let claim = "The courier sent the parcels";
        for record in [
            "The courier sent the parcels. The courier did not send any letters.",
            "The courier sent the parcels. The merchant did not send any parcels.",
            "The courier sent the parcels. The courier did not send any parcels yesterday.",
            "The courier sent the parcels. The courier did not send any parcels?",
            "The courier sent the parcels. If the courier did not send any parcels.",
            "The courier sent the parcels. The courier did not send any parcels. This is hypothetical.",
            "The courier sent the parcels. Correction: The courier did not send any parcels.",
            "The courier sent the parcels. \"The courier did not send any parcels.\"",
        ] {
            assert!(crate::noul_evidence::atomic_denial_conflict(record, claim).is_none(), "{record}");
        }
    }

    #[test]
    fn nominal_event_denials_refute_only_the_same_action_and_event_class() {
        use crate::noul_evidence::analyze;
        for (state, claim) in [
            ("Inspector 42 did not authorize an inspection.", "Inspector 42 authorized inspection of the west platform"),
            ("The foreman did not order any replacement.", "The foreman ordered the replacement of the motor"),
            ("Technician 07 checked the panel but did not request a repair.", "Technician 07 requested repair of the control panel"),
            ("Archivist 31 asked for the index to be printed but did not request a digitization.", "Archivist 31 requested digitization of the collection"),
        ] {
            let attribution = analyze(state, claim);
            assert_eq!(attribution.outcome().0, "negative", "{state} / {claim}: {attribution:?}");
            assert_eq!(attribution.coverage, 1.0);
            let answer = evaluate_noul_open_world_scoped(state, claim, None, None, None);
            assert_eq!(answer.state, NoulDecisionState::False, "{state} / {claim}: {answer:?}");
            assert_eq!(answer.reason, "atomic_event_class_denial");
            assert!(!answer.used_neural_encoder && !answer.action_authorized);
        }
        let claim = "Technician 07 requested repair of the control panel";
        for state in [
            "Technician 08 did not request a repair.",
            "Technician 07 did not authorize a repair.",
            "Technician 07 did not request a replacement.",
            "Technician 07 did not request a repair of the pump.",
            "Technician 07 did not request a temporary repair.",
            "Technician 07 did not request a repair yesterday.",
            "Technician 07 did not request a repair?",
            "If Technician 07 did not request a repair.",
            "Technician 07 might not request a repair.",
            "Technician 07 checked the panel. But did not request a repair.",
            "Technician 07 checked the panel but Technician 08 did not request a repair.",
            "Technician 07 asked for the panel to be repaired but did not request a repair.",
            "Technician 07 said that the assistant checked the panel but did not request a repair.",
            "Technician 07 checked the panel but did not request a repair if approved.",
            "Technician 07 did not request a repair but requested repair of the control panel.",
            "Technician 07 did not request a repair. Technician 07 requested repair of the control panel.",
        ] {
            assert!(!crate::noul_evidence::atomic_event_class_denial(state, claim), "{state}");
        }
        assert!(!crate::noul_evidence::atomic_event_class_denial(
            "Inspector 42 inspected the panel but did not perform an inspection.",
            "Inspector 42 performed inspection of the panel"
        ));
        let denial = "Technician 07 did not request a repair.";
        for state in [format!("{denial} {claim}."), format!("{claim}. {denial}")] {
            assert_eq!(analyze(&state, claim).outcome().0, "conflicting");
            assert_eq!(
                evaluate_noul_open_world_scoped(&state, claim, None, None, None).state,
                NoulDecisionState::ConflictingEvidence
            );
        }
        for records in [[denial, claim], [claim, denial]] {
            assert_eq!(
                evaluate_noul_open_world_records_scoped(&records, claim, None, None, None).state,
                NoulDecisionState::ConflictingEvidence
            );
        }
    }

    #[test]
    fn quantified_object_denial_preserves_class_and_action_scope() {
        use crate::noul_evidence::{analyze, atomic_quantified_object_denial};
        for (state, claim) in [
            (
                "The courier did not send any parcels.",
                "The courier sent the parcels",
            ),
            (
                "The librarian did not lend any book.",
                "The librarian lent the book",
            ),
            (
                "The technician did not inspect any valves.",
                "The technician inspected the valves",
            ),
            (
                "A arquiteta não revisou nenhum projeto.",
                "A arquiteta revisou o projeto",
            ),
            (
                "O técnico não reparou nenhuma válvula.",
                "O técnico reparou a válvula",
            ),
        ] {
            assert!(
                atomic_quantified_object_denial(state, claim),
                "{state} / {claim}"
            );
            let ev = analyze(state, claim);
            assert_eq!(ev.outcome().0, "negative", "{state} / {claim}");
            let result = evaluate_noul_open_world_scoped(state, claim, None, None, None);
            assert_eq!(result.state, NoulDecisionState::False);
            assert_eq!(result.reason, "atomic_quantified_object_denial");
            assert!(!result.used_neural_encoder && !result.action_authorized);
        }
        for (state, claim) in [
            (
                "The courier did not send any parcels.",
                "The merchant sent the parcels",
            ),
            (
                "The courier did not send any parcels.",
                "The courier bought the parcels",
            ),
            (
                "The courier did not send any parcels.",
                "The courier sent the letters",
            ),
            (
                "The courier did not send any parcels.",
                "The courier sent the parcel",
            ),
            (
                "The courier did not send any parcels.",
                "The courier sent the fake parcels",
            ),
            (
                "The courier did not send any red parcels.",
                "The courier sent the parcels",
            ),
            (
                "The courier did not send all parcels.",
                "The courier sent the parcels",
            ),
            (
                "The courier did not send the parcels.",
                "The courier sent the parcels",
            ),
            (
                "The courier did not send any parcels yesterday.",
                "The courier sent the parcels",
            ),
            (
                "If the courier did not send any parcels.",
                "The courier sent the parcels",
            ),
            (
                "The courier did not send any parcels?",
                "The courier sent the parcels",
            ),
            (
                "The courier did not send any parcels. The courier sent the parcels.",
                "The courier sent the parcels",
            ),
            (
                "A arquiteta não revisou nenhum projeto.",
                "A arquiteta revisou o projeto residencial",
            ),
            (
                "A arquiteta não revisou nenhum projeto comercial.",
                "A arquiteta revisou o projeto",
            ),
            (
                "A arquiteta não revisou nenhum projeto.",
                "A arquiteta assinou o projeto",
            ),
            (
                "A arquiteta revisou algum projeto.",
                "A arquiteta revisou o projeto",
            ),
            (
                "O técnico não reparou nenhuma válvula.",
                "O técnico reparou a bomba",
            ),
            (
                "O técnico não reparou nenhuma válvula.",
                "O técnico reparou a valvula",
            ),
        ] {
            assert!(
                !atomic_quantified_object_denial(state, claim),
                "{state} / {claim}"
            );
        }
    }

    #[test]
    fn action_voice_conflicts_distinguish_negation_from_contradiction() {
        let positive = "The buyer chose the chair";
        let negative = "The buyer did not choose the chair";
        for (claim, positive_supports) in [
            ("The chair was chosen by the buyer", true),
            ("The chair was not chosen by the buyer", false),
            (negative, false),
        ] {
            for records in [[positive, negative], [negative, positive]] {
                let record = format!("{}. {}.", records[0], records[1]);
                let typed = crate::noul_evidence::analyze(&record, claim);
                assert_eq!(
                    typed.outcome().0,
                    "conflicting",
                    "{record} / {claim}: {typed:?}"
                );
                for result in [
                    evaluate_noul_open_world_scoped(&record, claim, None, None, None),
                    evaluate_noul_open_world_records_scoped(&records, claim, None, None, None),
                ] {
                    assert_eq!(
                        result.state,
                        NoulDecisionState::ConflictingEvidence,
                        "{record} / {claim}: {result:?}"
                    );
                    assert!(
                        !result.used_neural_encoder && !result.decided && !result.action_authorized
                    );
                    assert_eq!(result.evidence_items.len(), 2);
                    for (slot, text) in result.evidence_items.iter().zip(records) {
                        let negated = text == negative;
                        let supports = if negated {
                            !positive_supports
                        } else {
                            positive_supports
                        };
                        assert_eq!(slot.text, text);
                        assert_eq!(slot.negated_polarity, negated);
                        assert_eq!(slot.entail_score, if supports { 1.0 } else { 0.0 });
                        assert_eq!(slot.contradict_score, if supports { 0.0 } else { 1.0 });
                    }
                }
            }
        }
    }

    #[test]
    fn explicit_action_voice_relation_respects_both_polarities() {
        for (state, claim, expected) in [
            (
                "The buyer chose the chair.",
                "The chair was chosen by the buyer",
                true,
            ),
            (
                "The chair was chosen by the buyer.",
                "The buyer chose the chair",
                true,
            ),
            (
                "The buyer chose the chair.",
                "The chair was not chosen by the buyer",
                false,
            ),
            (
                "The chair was chosen by the buyer.",
                "The buyer did not choose the chair",
                false,
            ),
            (
                "The buyer did not choose the chair.",
                "The chair was not chosen by the buyer",
                true,
            ),
            (
                "The chair was not chosen by the buyer.",
                "The buyer did not choose the chair",
                true,
            ),
        ] {
            let evidence = crate::noul_evidence::analyze(state, claim);
            assert_eq!(
                evidence.outcome().0,
                if expected { "affirmative" } else { "negative" },
                "{state} / {claim}: {evidence:?}"
            );
            let result = evaluate_noul_open_world_scoped(state, claim, None, None, None);
            assert_eq!(
                result.state,
                if expected {
                    NoulDecisionState::True
                } else {
                    NoulDecisionState::False
                },
                "{state} / {claim}: {result:?}"
            );
            assert!(!result.action_authorized);
        }
    }

    #[test]
    fn irregular_denial_preserves_participants_across_active_and_passive_voice() {
        for (state, claim) in [
            (
                "The courier did not send the parcel.",
                "The parcel was sent by the courier",
            ),
            (
                "The parcel was not sent by the courier.",
                "The courier sent the parcel",
            ),
            (
                "The buyer did not choose the chair.",
                "The chair was chosen by the buyer",
            ),
            (
                "The chair was not chosen by the buyer.",
                "The buyer chose the chair",
            ),
            (
                "The engineer did not build the prototype.",
                "The prototype was built by the engineer",
            ),
            (
                "The prototype was not built by the engineer.",
                "The engineer built the prototype",
            ),
        ] {
            let evidence = crate::noul_evidence::analyze(state, claim);
            assert_eq!(
                evidence.outcome().0,
                "negative",
                "{state} / {claim}: {evidence:?}"
            );
            let result = evaluate_noul_open_world_scoped(state, claim, None, None, None);
            assert_eq!(
                result.state,
                NoulDecisionState::False,
                "{state} / {claim}: {result:?}"
            );
            assert_eq!(result.reason, "atomic_irregular_past_denial");
            assert!(!result.used_neural_encoder && !result.action_authorized);
        }
        for (state, claim) in [
            (
                "The parcel was not sent by the courier.",
                "The merchant sent the parcel",
            ),
            (
                "The parcel was not sent by the courier.",
                "The courier sent the letter",
            ),
            (
                "The parcel was not sent by the courier.",
                "The parcel sent the courier",
            ),
            (
                "The parcel was not sent by the courier.",
                "The courier sold the parcel",
            ),
            (
                "The parcel was not sent by the courier.",
                "The courier sent the red parcel",
            ),
            ("The parcel was not sent.", "The courier sent the parcel"),
            (
                "The parcel was not sent by the courier yesterday.",
                "The courier sent the parcel",
            ),
            (
                "If the parcel was not sent by the courier.",
                "The courier sent the parcel",
            ),
            (
                "The parcel was not sent by the courier?",
                "The courier sent the parcel",
            ),
            (
                "The parcel was not sent by the courier.",
                "The courier did not send the parcel",
            ),
            (
                "The parcel was not sent by the courier.",
                "The courier sends the parcel",
            ),
            (
                "The courier did not send the parcel.",
                "The parcel was sent",
            ),
            (
                "The courier did not send the parcel.",
                "The parcel was sent by the merchant",
            ),
            (
                "The courier did not choose the parcel.",
                "The parcel was chose by the courier",
            ),
        ] {
            assert!(
                !crate::noul_evidence::atomic_irregular_past_denial(state, claim),
                "{state} / {claim}"
            );
        }
    }

    #[test]
    fn additional_irregular_actions_preserve_polarity_and_voice() {
        use crate::noul_evidence::atomic_irregular_action_relation;
        for (base, past, part, actor, object) in [
            ("break", "broke", "broken", "operator", "seal"),
            ("draw", "drew", "drawn", "artist", "portrait"),
            ("throw", "threw", "thrown", "player", "ball"),
            ("tear", "tore", "torn", "worker", "sheet"),
            ("steal", "stole", "stolen", "thief", "wallet"),
        ] {
            let positive = format!("The {actor} {past} the {object}");
            let negative = format!("The {actor} did not {base} the {object}");
            let passive = format!("The {object} was {part} by the {actor}");
            let passive_negative = format!("The {object} was not {part} by the {actor}");
            for (state, claim, expected) in [
                (&negative, &positive, false),
                (&negative, &passive, false),
                (&passive_negative, &positive, false),
                (&positive, &passive, true),
                (&passive_negative, &negative, true),
            ] {
                assert_eq!(
                    atomic_irregular_action_relation(state, claim).map(|r| r.0),
                    Some(expected),
                    "{state} / {claim}"
                );
                let result = evaluate_noul_open_world_scoped(state, claim, None, None, None);
                assert_eq!(
                    result.state,
                    if expected {
                        NoulDecisionState::True
                    } else {
                        NoulDecisionState::False
                    },
                    "{state} / {claim}: {result:?}"
                );
                assert!(!result.used_neural_encoder && !result.action_authorized);
            }
            for unrelated in [
                format!("The {actor} did not {base} the other {object}"),
                format!("The witness did not {base} the {object}"),
                format!("The {actor} did not {base} the {object} yesterday"),
                format!("If the {actor} did not {base} the {object}"),
                format!("The {object} was not {part}"),
            ] {
                assert_eq!(
                    atomic_irregular_action_relation(&unrelated, &positive),
                    None,
                    "{unrelated}"
                );
            }
            let conflict = format!("{positive}. {negative}.");
            assert_eq!(
                crate::noul_evidence::analyze(&conflict, &positive)
                    .outcome()
                    .0,
                "conflicting",
                "{conflict}"
            );
        }
    }

    #[test]
    fn portuguese_unverified_action_scope_cannot_vote_in_open_world() {
        let claim = "O mecânico removeu a peça";
        for state in [
            "Um mecânico removeu a peça.",
            "O mecânico removeu uma peça.",
            "Os mecânicos removeu a peça.",
            "Um mecânico não removeu a peça.",
        ] {
            let result = evaluate_noul_open_world_scoped(state, claim, None, None, None);
            assert_eq!(
                result.state,
                NoulDecisionState::Unknown,
                "{state}: {result:?}"
            );
            assert!(result
                .evidence_items
                .iter()
                .all(|item| item.entail_score == 0.0 && item.contradict_score == 0.0));
            let result =
                evaluate_noul_open_world_records_scoped(&[state, claim], claim, None, None, None);
            assert_eq!(result.state, NoulDecisionState::True, "{state}: {result:?}");
        }
    }

    #[test]
    fn irregular_past_denial_requires_identical_actor_and_object() {
        use crate::noul_evidence::{analyze, atomic_irregular_past_denial};
        for (state, claim) in [
            (
                "The librarian did not lend the astronomy book.",
                "The librarian lent the astronomy book",
            ),
            (
                "The courier did not send the parcel.",
                "The courier sent the parcel",
            ),
            (
                "The merchant did not sell the bicycle.",
                "The merchant sold the bicycle",
            ),
            (
                "The engineer did not build the prototype.",
                "The engineer built the prototype",
            ),
            (
                "The shopper did not buy the lamp.",
                "The shopper bought the lamp",
            ),
            (
                "The buyer did not choose the blue chair.",
                "The buyer chose the blue chair",
            ),
        ] {
            assert!(
                atomic_irregular_past_denial(state, claim),
                "{state} / {claim}"
            );
            let ev = analyze(state, claim);
            assert_eq!(ev.outcome().0, "negative");
            assert_eq!(ev.coverage, 1.0);
            let result = evaluate_noul_open_world_scoped(state, claim, None, None, None);
            assert_eq!(result.state, NoulDecisionState::False);
            assert_eq!(result.reason, "atomic_irregular_past_denial");
            assert!(result.evidence_items[0].negated_polarity);
            assert!(!result.used_neural_encoder && !result.action_authorized);
        }
        for (state, claim) in [
            (
                "The editor did not write the article.",
                "The editor wrote the article",
            ),
            (
                "The courier did not send the parcel.",
                "The merchant sent the parcel",
            ),
            (
                "The courier did not send the parcel.",
                "The courier sent the letter",
            ),
            (
                "The courier did not send the parcel.",
                "The courier sold the parcel",
            ),
            (
                "The courier did not send the parcel.",
                "The courier sent the blue parcel",
            ),
            (
                "The courier did not send the parcel.",
                "The courier did not send the parcel",
            ),
            (
                "The courier did not send the parcel yesterday.",
                "The courier sent the parcel",
            ),
            (
                "The courier did not send any parcels.",
                "The courier sent the parcel",
            ),
            (
                "The courier did not only send the parcel.",
                "The courier sent the parcel",
            ),
            (
                "If the courier did not send the parcel.",
                "The courier sent the parcel",
            ),
            (
                "The manager says the courier did not send the parcel.",
                "The courier sent the parcel",
            ),
            (
                "The courier did not send the parcel?",
                "The courier sent the parcel",
            ),
            (
                "The courier did not send the parcel. The courier sent the parcel.",
                "The courier sent the parcel",
            ),
            (
                "The courier did not send the parcel and letter.",
                "The courier sent the parcel and letter",
            ),
        ] {
            assert!(
                !atomic_irregular_past_denial(state, claim),
                "{state} / {claim}"
            );
        }
    }

    #[test]
    fn reporting_prefix_preserves_unicode_and_outer_report_scope() {
        for (record, expected) in [
            (
                "O técnico afirma que a válvula está aberta.",
                "a válvula está aberta.",
            ),
            (
                "A comissão confirma que o relatório foi entregue.",
                "o relatório foi entregue.",
            ),
            (
                "The inspector reports that the technician says the unit is active.",
                "the technician says the unit is active.",
            ),
            (
                "The inspector says that the technician confirms the result.",
                "the technician confirms the result.",
            ),
            (
                "The inspector reports that the unit is active.",
                "the unit is active.",
            ),
        ] {
            assert_eq!(strip_reporting_prefix(record), expected, "{record}");
        }
    }

    #[test]
    fn exact_reporting_act_proof_preserves_report_scope() {
        for claim in [
            "The regional board confirms monthly safety inspections",
            "O fiscal confirma que o terminal está ativo",
        ] {
            let state = format!("{claim}.");
            assert!(exact_reporting_act(&state, claim), "{claim}");
            let result = evaluate_noul_open_world_scoped(&state, claim, None, None, None);
            assert_eq!(result.state, NoulDecisionState::True);
            assert_eq!(result.reason, "exact_reporting_act_identity");
            assert_eq!(
                result.evidence_items[0].source,
                EvidenceSourceTag::ReportedClaim
            );
            assert!(!result.used_neural_encoder && !result.action_authorized);
        }
        for (state, claim) in [
            (
                "The inspector reports that the terminal is active.",
                "The terminal is active",
            ),
            (
                "The inspector reports that the terminal is active.",
                "The engineer reports that the terminal is active",
            ),
            (
                "The inspector says the terminal is active.",
                "The inspector reports that the terminal is active",
            ),
            (
                "The inspector reports that the terminal is not active.",
                "The inspector reports that the terminal is not active",
            ),
            (
                "If the inspector reports that the terminal is active.",
                "If the inspector reports that the terminal is active",
            ),
            (
                "The inspector might report that the terminal is active.",
                "The inspector might report that the terminal is active",
            ),
            (
                "\"The inspector reports that the terminal is active.\"",
                "The inspector reports that the terminal is active",
            ),
            (
                "The inspector reports that the terminal is active?",
                "The inspector reports that the terminal is active",
            ),
        ] {
            assert!(!exact_reporting_act(state, claim), "{state} / {claim}");
        }
        let result = evaluate_noul_open_world_scoped(
            "The inspector reports that the terminal is active.",
            "The terminal is active",
            None,
            None,
            None,
        );
        assert_eq!(result.state, NoulDecisionState::Unknown);
    }

    #[test]
    fn scoped_quantity_observations_survive_independent_record_order() {
        for (records, claim, expected) in [
            (
                vec!["Order 101 total is $180."],
                "Order 102 total exceeds $150",
                NoulDecisionState::Unknown,
            ),
            (
                vec!["Order A17 total is $120.", "Order B29 total is $180."],
                "Order B29 total exceeds $150",
                NoulDecisionState::True,
            ),
            (
                vec!["Order A17 total is $120.", "Order B29 total is $180."],
                "Order A17 total exceeds $150",
                NoulDecisionState::False,
            ),
            (
                vec!["Account 101 limit is $100.", "Account 102 balance is $180."],
                "Account 102 exceeds the limit",
                NoulDecisionState::Unknown,
            ),
            (
                vec![
                    "Account 101 balance is $120.",
                    "Account 101 balance is $180.",
                ],
                "Account 101 balance exceeds $150",
                NoulDecisionState::ConflictingEvidence,
            ),
        ] {
            for order in [records.clone(), records.into_iter().rev().collect()] {
                let result =
                    evaluate_noul_open_world_records_scoped(&order, claim, None, None, None);
                assert_eq!(result.state, expected, "{order:?} | {claim}: {result:?}");
                assert!(!result.action_authorized);
            }
        }
    }

    #[test]
    fn epistemic_modality_cannot_supply_facts_or_supersede_observations() {
        let profile = NoulCalibrationProfile::conservative();
        for (state, claim, expected) in [
            (
                "The card is probably locked.",
                "The card is locked",
                NoulDecisionState::Unknown,
            ),
            (
                "The card may not be locked.",
                "The card is locked",
                NoulDecisionState::Unknown,
            ),
            (
                "The card could remain locked.",
                "The card is locked",
                NoulDecisionState::Unknown,
            ),
            (
                "O cartão provavelmente está bloqueado.",
                "O cartão está bloqueado",
                NoulDecisionState::Unknown,
            ),
            (
                "O cartão pode estar bloqueado.",
                "O cartão está bloqueado",
                NoulDecisionState::Unknown,
            ),
            (
                "The order total probably is $180.",
                "Order exceeds $150",
                NoulDecisionState::Unknown,
            ),
            (
                "The order total is $120. Correction: the order total probably is $180.",
                "Order exceeds $150",
                NoulDecisionState::False,
            ),
            (
                "The badge was activated on May 12.",
                "The badge was activated",
                NoulDecisionState::True,
            ),
            (
                "The Mayfield badge is valid.",
                "The Mayfield badge is valid",
                NoulDecisionState::True,
            ),
        ] {
            let result = evaluate_noul_open_world_scoped(state, claim, None, Some(&profile), None);
            assert_eq!(result.state, expected, "{state}: {result:?}");
            if expected == NoulDecisionState::Unknown {
                assert!(
                    split_clauses(state).iter().all(|c| !c.is_factual),
                    "{state}"
                );
            }
        }
    }

    #[test]
    fn nonfactual_quantities_cannot_override_observations() {
        let profile = NoulCalibrationProfile::conservative();
        for state in [
            "If the order total is $180, review the invoice.",
            "The order total might be $180.",
            "The order total will be $180 tomorrow.",
        ] {
            let result = evaluate_noul_v93(state, "Order exceeds $150", None, Some(&profile));
            assert_eq!(
                result.state,
                NoulDecisionState::Unknown,
                "{state}: {result:?}"
            );
        }
        for (state, expected) in [
            (
                "The order total is $120. The order total might be $180.",
                NoulDecisionState::False,
            ),
            (
                "The order total is $180. The order total might be $120.",
                NoulDecisionState::True,
            ),
            (
                "The order total is $120. The order total will be $180 tomorrow.",
                NoulDecisionState::False,
            ),
        ] {
            let result = evaluate_noul_v93(state, "Order exceeds $150", None, Some(&profile));
            assert_eq!(result.state, expected, "{state}: {result:?}");
        }
    }

    #[test]
    fn interrogative_evidence_cannot_vote_or_supply_quantities() {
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
            ("Is the order total $180?", "Order exceeds $150"),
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
                "The operator asked them if the tank contains 180 liters.",
                "The tank contains 180 liters",
            ),
        ] {
            let clauses = split_clauses(state);
            assert!(
                !clauses.is_empty() && clauses.iter().all(|c| !c.is_factual),
                "{state}: {clauses:?}"
            );
            let result = evaluate_noul_v93(
                state,
                claim,
                None,
                Some(&NoulCalibrationProfile::conservative()),
            );
            assert_eq!(
                result.state,
                NoulDecisionState::Unknown,
                "{state}: {result:?}"
            );
        }
        let result = evaluate_noul_v93(
            "The card is locked. Actually, is the card not locked?",
            "The card is locked",
            None,
            Some(&NoulCalibrationProfile::conservative()),
        );
        assert_eq!(result.state, NoulDecisionState::True, "{result:?}");
    }

    #[test]
    fn test_quantities_units_and_comparators() {
        let (ent, con) = compare_quantities("The order total is $180", "Order exceeds $150");
        assert!(ent && !con);
        let (ent2, con2) = compare_quantities("The package weighs 2 kg", "Weight is under 1500 g");
        assert!(!ent2 && con2);
    }

    #[test]
    fn independent_binary_assertion_survives_following_indirect_question() {
        for (state, claim, expected) in [
            (
                "The terminal is active, and the operator asked whether the terminal is inactive.",
                "The terminal is active",
                NoulDecisionState::True,
            ),
            (
                "A licença está inválida, mas a fiscal perguntou se a licença está válida.",
                "A licença está válida",
                NoulDecisionState::False,
            ),
            (
                "The terminal is active, and the operator asked whether the card is locked.",
                "The card is locked",
                NoulDecisionState::Unknown,
            ),
        ] {
            let clauses = split_clauses(state);
            assert_eq!(clauses.len(), 2, "{clauses:?}");
            assert!(
                clauses[0].is_factual && !clauses[1].is_factual,
                "{clauses:?}"
            );
            let result = evaluate_noul_v93(
                state,
                claim,
                None,
                Some(&NoulCalibrationProfile::conservative()),
            );
            assert_eq!(result.state, expected, "{state}: {result:?}");
        }
    }

    #[test]
    fn open_world_noul_uses_bounded_certificate_and_device_relations() {
        let expired = evaluate_noul_open_world_scoped(
            "Vendor B1 SOC 2 Type II certification expired and is no longer active.",
            "Vendor B1 holds active SOC 2 Type II certification",
            None,
            None,
            None,
        );
        assert_eq!(expired.state, NoulDecisionState::False, "{expired:?}");
        assert_eq!(expired.reason, "atomic_certificate_status_relation");
        assert!(!expired.used_neural_encoder);

        let active = evaluate_noul_open_world_scoped(
            "Vendor B2 holds active SOC 2 Type II certification.",
            "Vendor B2 holds active SOC 2 Type II certification",
            None,
            None,
            None,
        );
        assert_eq!(active.state, NoulDecisionState::True, "{active:?}");
        assert_eq!(active.reason, "atomic_certificate_status_relation");

        let incompatible = evaluate_noul_open_world_scoped(
            "O acesso foi realizado de um dispositivo nunca visto e incompatível com o histórico de Cliente 000.",
            "O acesso de Cliente 000 ocorreu de um dispositivo incompatível com o histórico",
            None,
            None,
            None,
        );
        assert_eq!(
            incompatible.state,
            NoulDecisionState::True,
            "{incompatible:?}"
        );
        assert_eq!(incompatible.reason, "atomic_device_origin_relation");

        let habitual = evaluate_noul_open_world_scoped(
            "O acesso foi realizado do dispositivo habitual de Cliente 001, já registrado anteriormente.",
            "O acesso de Cliente 001 ocorreu de um dispositivo incompatível com o histórico",
            None,
            None,
            None,
        );
        assert_eq!(habitual.state, NoulDecisionState::False, "{habitual:?}");
        assert_eq!(habitual.reason, "atomic_device_origin_relation");

        assert_eq!(
            crate::noul_evidence::atomic_certificate_status_relation(
                "Vendor B3 SOC 2 Type II certification expired and is no longer active.",
                "Vendor B4 holds active SOC 2 Type II certification",
            ),
            None
        );
        assert_eq!(
            crate::noul_evidence::atomic_certificate_status_relation(
                "Vendor B3 SOC 2 Type II certification expired and is no longer active.",
                "Vendor B3 holds active ISO 27001 certification",
            ),
            None
        );
        assert_eq!(
            crate::noul_evidence::atomic_certificate_status_relation(
                "If Vendor B3 SOC 2 Type II certification expires, it is no longer active.",
                "Vendor B3 holds active SOC 2 Type II certification",
            ),
            None
        );
        assert_eq!(
            crate::noul_evidence::atomic_device_origin_relation(
                "O acesso foi realizado de um dispositivo nunca visto e incompatível com o histórico de Cliente 000.",
                "O acesso de Cliente 001 ocorreu de um dispositivo incompatível com o histórico",
            ),
            None
        );
    }

    #[test]
    fn open_world_noul_resolves_exact_pix_history_and_settlement_counts() {
        let beneficiary = evaluate_noul_open_world_scoped(
            "O destinatário da transferência nunca havia recebido valores de Cliente 000.",
            "O destinatário é um beneficiário recorrente de Cliente 000",
            None,
            None,
            None,
        );
        assert_eq!(
            beneficiary.state,
            NoulDecisionState::False,
            "{beneficiary:?}"
        );
        assert_eq!(beneficiary.reason, "atomic_beneficiary_recurrence_relation");

        let single = evaluate_noul_open_world_scoped(
            "A single settled authorization for USD 157 appears under merchant reference M-1.",
            "Two settled authorizations appear for merchant reference M-1",
            None,
            None,
            None,
        );
        assert_eq!(single.state, NoulDecisionState::False, "{single:?}");
        assert_eq!(single.reason, "atomic_duplicate_settlement_relation");

        let two = evaluate_noul_open_world_scoped(
            "Two settled authorizations for USD 120 appear under merchant reference M-1.",
            "Two settled authorizations appear for merchant reference M-1",
            None,
            None,
            None,
        );
        assert_eq!(two.state, NoulDecisionState::True, "{two:?}");
        assert_eq!(two.reason, "atomic_duplicate_settlement_relation");

        for (record, claim) in [
            (
                "O destinatário da transferência nunca havia recebido valores de Cliente 000.",
                "O destinatário é um beneficiário recorrente de Cliente 001",
            ),
            (
                "A single settled authorization for USD 157 appears under merchant reference M-1.",
                "Two settled authorizations appear for merchant reference M-2",
            ),
        ] {
            assert_eq!(
                crate::noul_evidence::atomic_beneficiary_recurrence_relation(record, claim),
                None
            );
            assert_eq!(
                crate::noul_evidence::atomic_duplicate_settlement_relation(record, claim),
                None
            );
        }

        let mixed = evaluate_noul_open_world_records_scoped(
            &[
                "A single settled authorization for USD 157 appears under merchant reference M-1.",
                "Two settled authorizations for USD 120 appear under merchant reference M-1.",
            ],
            "Two settled authorizations appear for merchant reference M-1",
            None,
            None,
            None,
        );
        assert_eq!(
            mixed.state,
            NoulDecisionState::ConflictingEvidence,
            "independent contradictory records must remain conflicting: {mixed:?}"
        );
    }

    #[test]
    fn open_world_noul_resolves_addendum_termination_without_cross_document_trust() {
        let terminated = evaluate_noul_open_world_scoped(
            "The regional addendum terminates automatic renewal and requires a new signed order form.",
            "The regional addendum terminates automatic renewal",
            None,
            None,
            None,
        );
        assert_eq!(terminated.state, NoulDecisionState::True, "{terminated:?}");
        assert_eq!(terminated.reason, "atomic_renewal_termination_relation");

        let confirmed = evaluate_noul_open_world_scoped(
            "The regional addendum confirms automatic renewal for twelve months with 30 days notice.",
            "The regional addendum terminates automatic renewal",
            None,
            None,
            None,
        );
        assert_eq!(confirmed.state, NoulDecisionState::False, "{confirmed:?}");
        assert_eq!(confirmed.reason, "atomic_renewal_termination_relation");

        let mixed = evaluate_noul_open_world_records_scoped(
            &[
                "The regional addendum terminates automatic renewal and requires a new signed order form.",
                "The regional addendum confirms automatic renewal for twelve months with 30 days notice.",
            ],
            "The regional addendum terminates automatic renewal",
            None,
            None,
            None,
        );
        assert_eq!(
            mixed.state,
            NoulDecisionState::ConflictingEvidence,
            "{mixed:?}"
        );
    }

    #[test]
    fn test_discourse_offsets_preserve_accented_utf8_and_copulas() {
        for (state, expected) in [
            (
                "A inspeção terminou, porém o relatório ainda está pendente.",
                vec!["A inspeção terminou", "o relatório ainda está pendente"],
            ),
            (
                "A autorização foi negada mas o técnico confirmou a revisão.",
                vec!["A autorização foi negada", "o técnico confirmou a revisão"],
            ),
            (
                "O técnico confirmou a inspeção e a equipe assinou o relatório.",
                vec![
                    "O técnico confirmou a inspeção",
                    "a equipe assinou o relatório",
                ],
            ),
            (
                "A autorização solicitada é válida para todos os equipamentos.",
                vec!["A autorização solicitada é válida para todos os equipamentos"],
            ),
        ] {
            let clauses = split_clauses(state);
            assert_eq!(
                clauses.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
                expected,
                "{state}"
            );
            assert!(clauses.iter().all(|c| state.contains(&c.text)));
        }
    }

    #[test]
    fn test_negative_auxiliary_inherits_subject_without_rewriting_evidence() {
        let clauses =
            split_clauses("Operator 17 inspected the console but did not approve the update.");
        assert_eq!(clauses.len(), 2);
        assert_eq!(clauses[1].inherited_subject.as_deref(), Some("Operator 17"));
        assert_eq!(clauses[1].text, "did not approve the update");
        assert_eq!(
            clauses[1].inference_text(),
            "Operator 17 did not approve the update"
        );
        let features = extract_pair_structural_features(
            &clauses[1].inference_text(),
            "Operator 17 approved the update",
        );
        assert!(features[1] > 0.5);
        assert_eq!(features[6], 0.0);
        for state in [
            "Operator 17 inspected the console. But did not approve the update.",
            "Operator 17 inspected the console but Operator 18 did not approve the update.",
            "If Operator 17 inspected the console but did not approve the update.",
        ] {
            assert!(
                split_clauses(state)
                    .iter()
                    .all(|clause| clause.inherited_subject.is_none()),
                "{state}"
            );
        }
    }

    #[test]
    fn test_shared_passive_predicate_keeps_subject_and_independent_subjects_split() {
        for state in [
            "The certificate was reviewed and signed by the inspector.",
            "The certificate was reviewed, and signed by the inspector.",
            "O certificado foi revisado e assinado pelo inspetor.",
        ] {
            assert_eq!(split_clauses(state).len(), 1, "{state}");
        }
        assert_eq!(
            split_clauses("The certificate was reviewed and the inspector signed the report.")
                .len(),
            2
        );
        assert_eq!(
            split_clauses("The certificate was reviewed but the inspector rejected it.").len(),
            2
        );
    }

    #[test]
    fn test_nonfactual_and_cross_entity_updates_do_not_supersede() {
        for state in [
            "The container A17 is sealed. Actually, the container B29 is not sealed.",
            "The container A17 was sealed yesterday. The container B29 is not sealed today.",
            "The container A17 is sealed. Actually, maybe the container A17 is not sealed.",
            "The container A17 was sealed yesterday. If the container A17 is not sealed today, inspect it.",
        ] {
            let clauses = split_clauses(state);
            assert!(!clauses[0].superseded, "{state}: {clauses:?}");
        }
        let clauses = split_clauses(
            "The container A17 is sealed. Actually, the container A17 is not sealed.",
        );
        assert!(clauses[0].superseded);
    }

    #[test]
    fn test_correction_supersedes_earlier_clause_while_unresolved_conflicts() {
        let out_corr = evaluate_noul_v93(
            "Previously status was pending. Update: payment is approved",
            "Payment is approved",
            None,
            None,
        );
        assert_eq!(out_corr.state, NoulDecisionState::True);

        let out_conflict = evaluate_noul_v93(
            "Billing log says invoice is paid. Gateway monitor shows invoice is not paid.",
            "Invoice is paid",
            None,
            None,
        );
        assert_eq!(out_conflict.state, NoulDecisionState::ConflictingEvidence);
    }

    #[test]
    fn test_conditional_and_entity_mismatch_map_to_unknown() {
        let out_cond = evaluate_noul_v93(
            "Se o servidor tivesse reiniciado, o pedido seria cancelado.",
            "O pedido foi cancelado",
            None,
            None,
        );
        assert_eq!(out_cond.state, NoulDecisionState::Unknown);

        let out_ent = evaluate_noul_v93(
            "Order #401 was delivered yesterday.",
            "Order #998 was delivered yesterday",
            None,
            None,
        );
        assert_eq!(out_ent.state, NoulDecisionState::Unknown);
    }

    #[test]
    fn test_v96_quantity_precedence_and_zero_overlap_neutral_guard() {
        let q03 = evaluate_noul_v93(
            "Primary storage volume free space is 2560 MiB; secondary scratch disk free space is 512 MiB.",
            "Secondary scratch disk exceeds 2 GiB.",
            None,
            None,
        );
        assert_eq!(q03.state, NoulDecisionState::False, "q95_03: {q03:?}");

        let q04 = evaluate_noul_v93(
            "Auditoria A afirma saldo bloqueado de R$ 1.800,00; auditoria B registra saldo livre de R$ 1.800,00 na mesma conta.",
            "O saldo encontra-se bloqueado segundo todas as auditorias.",
            None,
            None,
        );
        assert_eq!(
            q04.state,
            NoulDecisionState::ConflictingEvidence,
            "q95_04: {q04:?}"
        );

        let q06 = evaluate_noul_v93(
            "Service uptime dropped 4 percentage points from 99% to 95%.",
            "Uptime dropped by 4 percent.",
            None,
            None,
        );
        assert_eq!(q06.state, NoulDecisionState::Unknown, "q95_06: {q06:?}");

        let q12 = evaluate_noul_v93(
            "Medical freezer temperature rose to 293.15 Kelvin briefly; backup alarm logs confirm sensor reading exceeded +15 Celsius threshold.",
            "Temperature exceeded threshold cleanly without contradiction.",
            None,
            None,
        );
        assert_eq!(q12.state, NoulDecisionState::True, "q95_12: {q12:?}");
    }
}
