//! Canonical 4-state Noul semantic reasoning specialist (V9.3).
//!
//! Combines multi-clause epistemic parsing (conditionals, hypotheticals, hedging,
//! reported claims, explicit self-corrections), bilingual EN/PT-BR negation &
//! negative-concord handling, structured quantity/duration/currency comparison,
//! transitive subject-object role-swap checks, temporal consistency, and entity
//! isolation with the pure-Rust V9.3 neural sequence + cross-attention relation
//! encoder when loaded in `SemanticCompilerModel`.

use crate::jev_playground::NoulDecisionState;
use crate::noul_evidence::ANTONYMS;
use crate::noul_predicates::parse_numeric_str;
use crate::semantic_compiler::SemanticCompilerModel;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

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
    ("liberado", "retido"),
    ("liberado", "congelado"),
    ("liberado", "bloqueado"),
    ("liberada", "retida"),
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
        let low = ch.to_ascii_lowercase();
        let mapped = match low {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
            'ç' | 'Ç' => 'c',
            'ñ' | 'Ñ' => 'n',
            other => other,
        };
        out.push(mapped);
    }
    out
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
    "ja", "ainda", "tambem",
];

pub fn stem_content_en_pt(tok: &str) -> String {
    let t = fold_ascii_lower(tok);
    if t.len() <= 3 {
        return t;
    }
    match t.as_str() {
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
        _ => {}
    }
    for suf in [
        "amentos", "amento", "acoes", "acao", "ments", "ment", "tions", "tion", "sions", "sion",
        "mente", "idades", "idade", "ando", "endo", "indo", "aram", "eram", "iram", "ados", "adas",
        "idos", "idas", "ado", "ada", "ido", "ida", "ou", "ed", "ing", "ers", "er", "es", "s",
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
    t
}

pub fn content_stems(text: &str) -> Vec<String> {
    tokenize_folded_words(text)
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

fn split_discourse_clauses(text: &str) -> Vec<String> {
    let normalized = text
        .replace('\r', "\n")
        .replace(['!', '?'], ".")
        .replace(";", ". ")
        .replace(" -> ", ". ")
        .replace('\n', ". ");
    let mut raw_pieces = Vec::new();
    for sent in normalized.split('.') {
        let s = sent.trim();
        if s.is_empty() {
            continue;
        }
        let lower = fold_ascii_lower(s);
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
                if abs_pos > 3 && abs_pos < s.len() {
                    split_points.push(abs_pos);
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
                if abs_pos > 5 && abs_pos + conj.len() + 5 < lower.len() {
                    let left_wc = lower[..abs_pos].split_whitespace().count();
                    let right_wc = lower[abs_pos + conj.len()..].split_whitespace().count();
                    if left_wc >= min_words && right_wc >= min_words {
                        split_points.push(abs_pos);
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
                if let Some(rest) = out
                    .get(..pfx.len())
                    .filter(|h| fold_ascii_lower(h) == pfx)
                    .and_then(|_| out.get(pfx.len()..))
                {
                    out = rest.trim();
                }
            }
            out.to_string()
        };
        if split_points.is_empty() {
            raw_pieces.push(s.to_string());
        } else {
            for pt in split_points {
                if pt > start && s.is_char_boundary(start) && s.is_char_boundary(pt) {
                    let piece = trim_clause_edge(&s[start..pt]);
                    if !piece.is_empty() {
                        raw_pieces.push(piece);
                    }
                    start = pt;
                }
            }
            if start < s.len() && s.is_char_boundary(start) {
                let tail = trim_clause_edge(&s[start..]);
                if !tail.is_empty() {
                    raw_pieces.push(tail);
                }
            }
        }
    }
    if raw_pieces.is_empty() && !text.trim().is_empty() {
        raw_pieces.push(text.trim().to_string());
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
    let folded = fold_ascii_lower(trimmed);
    for cue in [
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
    ] {
        if let Some(pos) = folded.find(cue) {
            let start = pos + cue.len();
            if start < trimmed.len() && trimmed.is_char_boundary(start) {
                let tail = trimmed[start..].trim().trim_matches('"').trim();
                if tail.split_whitespace().count() >= 2 {
                    return tail.to_string();
                }
            }
        }
    }
    if let Some((_, rhs)) = trimmed.split_once(':') {
        let tail = rhs.trim().trim_matches('"').trim();
        if tail.split_whitespace().count() >= 2 {
            return tail.to_string();
        }
    }
    trimmed.to_string()
}

/// Clause decomposition + source/modality/correction tagging + bilingual polarity detection.
pub fn split_clauses(raw_state: &str) -> Vec<ClauseSpan> {
    let text = normalize_state_text_for_noul(raw_state);
    let pieces = split_discourse_clauses(&text);
    let total = pieces.len();
    let mut spans = Vec::with_capacity(total);

    for (idx, piece) in pieces.into_iter().enumerate() {
        let folded = fold_ascii_lower(&piece);
        let is_even_if = folded.contains("even if")
            || folded.contains("mesmo se")
            || folded.contains("even though")
            || folded.contains("embora ");
        let is_conditional = !is_even_if
            && (CONDITIONAL_MARKERS.iter().any(|m| folded.contains(m))
                || folded.starts_with("se ")
                || folded.contains(", se "));
        let is_hedged = HEDGED_MARKERS.iter().any(|m| folded.contains(m));
        let is_reported = !is_conditional && !is_hedged && has_reporting_attribution_frame(&folded);
        let is_correction = CORRECTION_MARKERS.iter().any(|m| folded.contains(m));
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
            || folded.contains("minutes ago")
            || folded.contains("ha pouco");

        let source = if is_conditional {
            EvidenceSourceTag::ConditionalHypothetical
        } else if is_hedged {
            EvidenceSourceTag::Hedged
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
        let temporal_tag = if is_past && !is_current {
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
        });
    }

    // Mark earlier clauses as superseded ONLY on explicit correction OR past->current
    // polarity/state updates on the SAME predicate topic (preserving orthogonal past facts!).
    for i in 0..spans.len() {
        let later_corr = spans[i].is_correction;
        let later_cur = spans[i].temporal_tag == "current";
        if !later_corr && !later_cur {
            continue;
        }
        let corr_stems = content_stems(&spans[i].text);
        let corr_set: HashSet<&str> = corr_stems.iter().map(String::as_str).collect();
        let later_neg = spans[i].negated_polarity;
        for prev in spans.iter_mut().take(i) {
            if !prev.is_factual {
                continue;
            }
            let prev_stems = content_stems(&prev.text);
            let prev_set: HashSet<&str> = prev_stems.iter().map(String::as_str).collect();
            let overlap = corr_set.intersection(&prev_set).count();
            let ant_flip = has_antonym_pair(&prev_stems, &corr_stems);
            let temporal_supersede = prev.temporal_tag == "past"
                && later_cur
                && (ant_flip || (overlap >= 1 && prev.negated_polarity != later_neg));
            if (later_corr && (overlap >= 1 || ant_flip)) || temporal_supersede {
                prev.superseded = true;
            }
        }
    }

    spans
}

fn is_portuguese_clause(words: &[String], raw: &str) -> bool {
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
                | "saldo"
                | "entrega"
                | "foi"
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
        "nothing", "none", "nowhere", "nobody", "sem",
    ];
    let pt_concord_reinforcers: &[&str] =
        &["nenhum", "nenhuma", "nada", "ninguem", "tampouco", "nem"];
    let multi_word_neg_phrases = [
        "failed to ",
        "fails to ",
        "unable to ",
        "refused to ",
        "declined to ",
        "by no means",
        "in no way",
        "under no circumstances",
        "on no account",
        "at no point",
        "not at all",
        "no longer",
        "far from ",
        "ceased to ",
        "deixou de ",
        "recusou ",
        "impedido de ",
        "incapaz de ",
        "de forma alguma",
        "de modo algum",
        "de jeito nenhum",
        "de maneira nenhuma",
        "em hipotese alguma",
        "nao mais",
        "parou de ",
    ];
    let neg_morph_prefixes: &[&str] = &["un", "im", "in", "il", "ir", "des", "dis"];

    let mut neg_count = 0usize;
    let mut has_nao = false;
    let mut has_pt_concord = false;
    let mut morph_neg_count = 0usize;
    let mut matched_multi_no = false;

    for pat in multi_word_neg_phrases {
        if folded.contains(pat) {
            neg_count += 1;
            if pat.contains("no ") || pat.contains("nenhum") {
                matched_multi_no = true;
            }
        }
    }

    for w in &words {
        if *w == "nao" || *w == "nunca" || *w == "jamais" {
            has_nao = true;
            neg_count += 1;
        } else if pt_concord_reinforcers.contains(&w.as_str()) {
            has_pt_concord = true;
            neg_count += 1;
        } else if *w == "no" {
            // In PT-BR, "no" is preposition "in the"; skip if PT or already counted via multi-word phrase.
            if !is_pt && !matched_multi_no {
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

    // PT-BR negative concord ("nao ha nenhum erro", "nao tem nada") is ONE semantic negation.
    if has_nao && has_pt_concord && morph_neg_count == 0 {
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

fn parse_raw_decimal_token(raw: &str) -> Option<(f64, String)> {
    let mut s = raw.trim().to_ascii_lowercase();
    let mut prefix_currency = false;
    if let Some(rest) = s.strip_prefix("r$") {
        s = rest.to_string();
        prefix_currency = true;
    } else if s.starts_with('$') || s.starts_with('€') || s.starts_with('£') {
        s = s.chars().skip(1).collect();
        prefix_currency = true;
    }
    let digit_start = s.find(|c: char| c.is_ascii_digit())?;
    if digit_start > 0 {
        return None;
    }
    let mut digit_end = 0usize;
    for (i, ch) in s.char_indices() {
        if ch.is_ascii_digit() || matches!(ch, '.' | ',') {
            digit_end = i + ch.len_utf8();
        } else {
            break;
        }
    }
    let num_raw = s[..digit_end].trim_end_matches(['.', ',']);
    let unit_tail = s[digit_end..]
        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '%')
        .to_string();
    if num_raw.is_empty() {
        return None;
    }
    // Distinguish thousands separators (`4.250` / `1,500`) from decimals (`2.5` / `2,5`).
    let normalized = if num_raw.contains(',') && num_raw.contains('.') {
        num_raw.replace(',', "")
    } else if num_raw.matches(',').count() == 1 {
        let parts: Vec<&str> = num_raw.split(',').collect();
        if parts.len() == 2 && parts[1].len() == 3 && !parts[0].is_empty() {
            format!("{}{}", parts[0], parts[1])
        } else {
            num_raw.replace(',', ".")
        }
    } else if num_raw.matches('.').count() == 1 {
        let parts: Vec<&str> = num_raw.split('.').collect();
        if parts.len() == 2 && parts[1].len() == 3 && prefix_currency {
            format!("{}{}", parts[0], parts[1])
        } else {
            num_raw.to_string()
        }
    } else {
        num_raw.to_string()
    };
    let v: f64 = normalized.parse().ok()?;
    let unit = if !unit_tail.is_empty() {
        unit_tail
    } else if prefix_currency {
        "currency".to_string()
    } else {
        String::new()
    };
    Some((v, unit))
}

fn scale_canonical_unit(val: f64, unit_raw: &str, fallback: &str) -> (f64, String) {
    let u = if !unit_raw.is_empty() {
        unit_raw
    } else {
        fallback
    };
    match u {
        "tb" => (val * 1024.0 * 1024.0, "mb".to_string()),
        "gb" => (val * 1024.0, "mb".to_string()),
        "mb" => (val, "mb".to_string()),
        "kb" => (val / 1024.0, "mb".to_string()),
        "kg" => (val * 1000.0, "grams".to_string()),
        "g" | "grams" | "gramas" => (val, "grams".to_string()),
        "days" | "day" | "dias" | "dia" => (val * 24.0, "hours".to_string()),
        "hours" | "hour" | "horas" | "hora" | "h" | "hr" | "hrs" => (val, "hours".to_string()),
        "minutes" | "minute" | "min" | "minutos" | "minuto" => (val / 60.0, "hours".to_string()),
        "ms" => (val / 1000.0, "seconds".to_string()),
        "s" | "sec" | "secs" | "seconds" | "segundos" => (val, "seconds".to_string()),
        "%" | "pct" | "percent" | "porcento" => (val, "percent".to_string()),
        "reais" | "dollars" | "brl" | "usd" | "eur" | "currency" => (val, "currency".to_string()),
        "c" | "celsius" => (val, "celsius".to_string()),
        "" => (val, "scalar".to_string()),
        other => (val, other.to_string()),
    }
}

pub fn extract_quantities(text: &str) -> Vec<ParsedQuantity> {
    let raw_toks: Vec<String> = fold_ascii_lower(text)
        .split_whitespace()
        .map(|s| {
            s.trim_matches(|c: char| {
                matches!(
                    c,
                    '(' | ')' | '[' | ']' | '"' | '\'' | ';' | ':' | '!' | '?'
                )
            })
            .trim_end_matches(['.', ','])
            .to_string()
        })
        .filter(|s| !s.is_empty())
        .collect();

    let mut out = Vec::new();
    for (idx, w) in raw_toks.iter().enumerate() {
        if !w.chars().any(|c| c.is_ascii_digit()) {
            continue;
        }
        let prev = idx
            .checked_sub(1)
            .and_then(|i| raw_toks.get(i))
            .map(String::as_str)
            .unwrap_or("");
        let prev2 = idx
            .checked_sub(2)
            .and_then(|i| raw_toks.get(i))
            .map(String::as_str)
            .unwrap_or("");
        let prev3 = idx
            .checked_sub(3)
            .and_then(|i| raw_toks.get(i))
            .map(String::as_str)
            .unwrap_or("");
        let next = raw_toks.get(idx + 1).map(String::as_str).unwrap_or("");
        if w.starts_with('#')
            || matches!(
                prev,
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
                    | "node"
                    | "region"
                    | "user"
            )
        {
            continue;
        }
        let parsed = if let Some((v, attached_unit)) = parse_raw_decimal_token(w) {
            let extra_cur =
                if attached_unit.is_empty() && matches!(prev, "r$" | "$" | "usd" | "brl" | "eur") {
                    "currency"
                } else {
                    ""
                };
            let next_clean = if attached_unit.is_empty() && extra_cur.is_empty() {
                next
            } else if !attached_unit.is_empty() {
                attached_unit.as_str()
            } else {
                extra_cur
            };
            Some(scale_canonical_unit(v, next_clean, ""))
        } else {
            parse_numeric_str(w)
                .map(|(v, u)| scale_canonical_unit(v, u.as_deref().unwrap_or(""), next))
        };

        if let Some((val, unit)) = parsed {
            let window_prev = format!("{prev3} {prev2} {prev}");
            let cmp = if window_prev.contains("no more than")
                || window_prev.contains("at most")
                || window_prev.contains("up to")
                || window_prev.contains("does not exceed")
                || window_prev.contains("not exceed")
                || window_prev.contains("no maximo")
                || window_prev.contains("nao excedeu")
                || window_prev.contains("nao ultrapassou")
                || prev == "max"
                || prev == "maximum"
                || prev == "ate"
            {
                QtyCmp::AtMost
            } else if window_prev.contains("at least")
                || window_prev.contains("greater than or equal")
                || window_prev.contains("pelo menos")
                || window_prev.contains("no minimo")
                || window_prev.contains("ao menos")
                || prev == "minimum"
                || prev == "min"
            {
                QtyCmp::AtLeast
            } else if window_prev.contains("more than")
                || window_prev.contains("greater than")
                || window_prev.contains("mais de")
                || window_prev.contains("maior que")
                || window_prev.contains("acima de")
                || window_prev.contains("superior a")
                || matches!(
                    prev,
                    "above"
                        | "over"
                        | "exceed"
                        | "exceeds"
                        | "exceeded"
                        | "exceeding"
                        | "acima"
                        | "ultrapassou"
                        | "excedeu"
                        | "superou"
                )
            {
                QtyCmp::GreaterThan
            } else if window_prev.contains("less than")
                || window_prev.contains("fewer than")
                || window_prev.contains("menos de")
                || window_prev.contains("menor que")
                || window_prev.contains("abaixo de")
                || window_prev.contains("inferior a")
                || matches!(prev, "under" | "below" | "abaixo")
            {
                QtyCmp::LessThan
            } else {
                QtyCmp::Exact
            };

            let mut ctx = HashSet::new();
            let lo = idx.saturating_sub(4);
            let hi = (idx + 5).min(raw_toks.len());
            for cw in &raw_toks[lo..hi] {
                if !cw.chars().any(|c| c.is_ascii_digit())
                    && !STOPWORDS_EN_PT.contains(&cw.as_str())
                    && cw.len() >= 3
                {
                    ctx.insert(stem_content_en_pt(cw));
                }
            }
            out.push(ParsedQuantity {
                value: val,
                canonical_unit: unit,
                comparator: cmp,
                context_stems: ctx,
            });
        }
    }
    out
}

/// Evaluates in-premise ceiling/minimum bounds vs observed counts when the hypothesis asks a threshold predicate without repeating numbers.
fn compare_in_premise_bounds(premise: &str, hypothesis: &str) -> Option<(bool, bool)> {
    let h_fold = fold_ascii_lower(hypothesis);
    let asks_within = h_fold.contains("within ")
        || h_fold.contains("under the limit")
        || h_fold.contains("below limit")
        || h_fold.contains("met the")
        || h_fold.contains("meet the")
        || h_fold.contains("complies")
        || h_fold.contains("compliant")
        || h_fold.contains("passed")
        || h_fold.contains("sufficient")
        || h_fold.contains("atende")
        || h_fold.contains("cumpriu")
        || h_fold.contains("respeit")
        || h_fold.contains("dentro do limite")
        || h_fold.contains("abaixo do limite")
        || h_fold.contains("suficiente")
        || h_fold.contains("no limite");
    let asks_exceeded = h_fold.contains("exceed")
        || h_fold.contains("over the limit")
        || h_fold.contains("above limit")
        || h_fold.contains("violat")
        || h_fold.contains("ultrapass")
        || h_fold.contains("exced")
        || h_fold.contains("acima do limite")
        || h_fold.contains("fora do limite")
        || h_fold.contains("insufficient")
        || h_fold.contains("insuficiente");
    if !asks_within && !asks_exceeded {
        return None;
    }

    let p_qs = extract_quantities(premise);
    if p_qs.len() < 2 {
        return None;
    }
    let mut upper_bounds = Vec::new();
    let mut lower_bounds = Vec::new();
    let mut observed_vals = Vec::new();
    for q in &p_qs {
        let is_up = q.context_stems.iter().any(|s| {
            matches!(
                s.as_str(),
                "cap"
                    | "ceil"
                    | "ceiling"
                    | "limit"
                    | "max"
                    | "maximum"
                    | "quot"
                    | "quota"
                    | "tet"
                    | "teto"
                    | "maxim"
                    | "threshold"
                    | "allow"
                    | "permit"
                    | "sla"
            )
        }) || matches!(q.comparator, QtyCmp::AtMost | QtyCmp::LessThan);
        let is_low = q.context_stems.iter().any(|s| {
            matches!(
                s.as_str(),
                "minim" | "minimum" | "requir" | "requer" | "least" | "pis"
            )
        }) || matches!(q.comparator, QtyCmp::AtLeast);
        if is_up {
            upper_bounds.push((q.value, q.canonical_unit.as_str()));
        } else if is_low {
            lower_bounds.push((q.value, q.canonical_unit.as_str()));
        } else {
            observed_vals.push((q.value, q.canonical_unit.as_str()));
        }
    }

    if let (Some(&(cap, cap_u)), Some(&(act, act_u))) = (upper_bounds.first(), observed_vals.last())
    {
        if cap_u == act_u || cap_u == "scalar" || act_u == "scalar" {
            let ok = act <= cap + 1e-6;
            return Some(if asks_within { (ok, !ok) } else { (!ok, ok) });
        }
    }
    if let (Some(&(min_req, min_u)), Some(&(act, act_u))) =
        (lower_bounds.first(), observed_vals.last())
    {
        if min_u == act_u || min_u == "scalar" || act_u == "scalar" {
            let ok = act + 1e-6 >= min_req;
            return Some(if asks_within { (ok, !ok) } else { (!ok, ok) });
        }
    }
    None
}

/// Returns `(entailed, contradicted)` quantity status between premise and hypothesis.
pub fn compare_quantities(premise: &str, hypothesis: &str) -> (bool, bool) {
    let p_qs = extract_quantities(premise);
    let h_qs = extract_quantities(hypothesis);
    if h_qs.is_empty() {
        return compare_in_premise_bounds(premise, hypothesis).unwrap_or((false, false));
    }
    if p_qs.is_empty() {
        return (false, false);
    }
    let p_stems: Vec<String> = content_stems(premise);
    let h_stems: Vec<String> = content_stems(hypothesis);
    let topic_shared = p_stems.iter().any(|p| {
        h_stems.iter().any(|h| {
            p == h || (p.len() >= 4 && h.len() >= 4 && p.as_bytes()[..4] == h.as_bytes()[..4])
        })
    }) || p_qs.iter().any(|pq| {
        h_qs.iter()
            .any(|hq| pq.canonical_unit != "scalar" && pq.canonical_unit == hq.canonical_unit)
    });
    if !topic_shared {
        return (false, false);
    }

    let mut any_entail = false;
    let mut any_contra = false;
    for hq in &h_qs {
        let has_ctx_hit = p_qs.iter().any(|pq| {
            (pq.canonical_unit == hq.canonical_unit
                || pq.canonical_unit == "scalar"
                || hq.canonical_unit == "scalar")
                && !pq.context_stems.is_disjoint(&hq.context_stems)
        });
        for pq in &p_qs {
            let compatible_unit = pq.canonical_unit == hq.canonical_unit
                || pq.canonical_unit == "scalar"
                || hq.canonical_unit == "scalar";
            if !compatible_unit {
                continue;
            }
            let ctx_shared = pq.context_stems.intersection(&hq.context_stems).count();
            let same_typed_unit =
                pq.canonical_unit != "scalar" && pq.canonical_unit == hq.canonical_unit;
            if ctx_shared == 0
                && (has_ctx_hit || (!same_typed_unit && (p_qs.len() > 1 || h_qs.len() > 1)))
            {
                continue;
            }
            let pv = pq.value;
            let hv = hq.value;
            let tol = (hv.abs() * 1e-4).max(1e-6);
            match hq.comparator {
                QtyCmp::GreaterThan => {
                    if pv > hv + tol {
                        any_entail = true;
                    } else if matches!(
                        pq.comparator,
                        QtyCmp::Exact | QtyCmp::LessThan | QtyCmp::AtMost
                    ) {
                        any_contra = true;
                    }
                }
                QtyCmp::AtLeast => {
                    if pv + tol >= hv {
                        any_entail = true;
                    } else if matches!(
                        pq.comparator,
                        QtyCmp::Exact | QtyCmp::LessThan | QtyCmp::AtMost
                    ) {
                        any_contra = true;
                    }
                }
                QtyCmp::LessThan => {
                    if pv + tol < hv {
                        any_entail = true;
                    } else if matches!(
                        pq.comparator,
                        QtyCmp::Exact | QtyCmp::GreaterThan | QtyCmp::AtLeast
                    ) {
                        any_contra = true;
                    }
                }
                QtyCmp::AtMost => {
                    if pv <= hv + tol {
                        any_entail = true;
                    } else if matches!(
                        pq.comparator,
                        QtyCmp::Exact | QtyCmp::GreaterThan | QtyCmp::AtLeast
                    ) {
                        any_contra = true;
                    }
                }
                QtyCmp::Exact => {
                    if matches!(pq.comparator, QtyCmp::Exact) {
                        if (pv - hv).abs() <= tol {
                            any_entail = true;
                        } else {
                            any_contra = true;
                        }
                    } else if (matches!(pq.comparator, QtyCmp::GreaterThan) && hv <= pv + tol)
                        || (matches!(pq.comparator, QtyCmp::LessThan) && hv + tol >= pv)
                        || (matches!(pq.comparator, QtyCmp::AtLeast) && hv + tol < pv)
                        || (matches!(pq.comparator, QtyCmp::AtMost) && hv > pv + tol)
                    {
                        any_contra = true;
                    }
                }
            }
        }
    }
    (any_entail, any_contra)
}

#[derive(Debug, Clone)]
pub struct RoleTriple {
    pub actor: String,
    pub rel_stem: String,
    pub patient: String,
}

const TRANSITIVE_REL_ROOTS: &[&str] = &[
    "hir", "contrat", "pay", "paid", "pag", "transfer", "send", "sent", "envi", "charg", "cobr",
    "block", "bloqu", "approv", "aprov", "assign", "atribu", "refund", "reembols", "replac",
    "substitu", "notif", "deliver", "entreg", "issu", "emit", "cancel", "clos", "fech", "ment",
    "orient", "supervis", "own", "pertenc", "aud", "revis", "review", "sold", "sell", "vend",
    "told", "tell", "gave", "give", "lent", "lend", "emprest", "wrote", "writ", "escrev", "built",
    "build", "took", "take", "met", "meet",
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
                            patient: dst,
                        });
                    }
                }
            }
        }
    }

    for (vi, vw) in words.iter().enumerate() {
        let stem = stem_content_en_pt(vw);
        let matched_rel = TRANSITIVE_REL_ROOTS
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
        }) && words[vi + 1..]
            .iter()
            .take(2)
            .any(|w| matches!(w.as_str(), "by" | "por" | "pelo" | "pela"));

        let left_toks: Vec<String> = words[..vi]
            .iter()
            .filter(|w| {
                !STOPWORDS_EN_PT.contains(&w.as_str())
                    && !matches!(w.as_str(), "was" | "were" | "is" | "been" | "foi" | "foram")
            })
            .cloned()
            .collect();
        let left_tail = left_toks.len().saturating_sub(2);
        let left = left_toks[left_tail..].join("_");
        let right: String = words[vi + 1..]
            .iter()
            .filter(|w| {
                !STOPWORDS_EN_PT.contains(&w.as_str())
                    && !matches!(
                        w.as_str(),
                        "to" | "by" | "por" | "pelo" | "pela" | "para" | "a"
                    )
            })
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("_");
        if left.is_empty() || right.is_empty() || left == right {
            continue;
        }
        return Some(if is_passive {
            RoleTriple {
                actor: right,
                rel_stem: stem,
                patient: left,
            }
        } else {
            RoleTriple {
                actor: left,
                rel_stem: stem,
                patient: right,
            }
        });
    }
    None
}

/// Detect reversed subject/object arguments across active, passive, or "from X to Y" frames.
pub fn detect_role_swap(premise: &str, hypothesis: &str) -> bool {
    let Some(pt) = extract_directional_triple(premise) else {
        return false;
    };
    let Some(ht) = extract_directional_triple(hypothesis) else {
        return false;
    };
    let a1 = stem_content_en_pt(&pt.actor);
    let b1 = stem_content_en_pt(&pt.patient);
    let a2 = stem_content_en_pt(&ht.actor);
    let b2 = stem_content_en_pt(&ht.patient);
    if a1 == b1 || a2 == b2 {
        return false;
    }
    let actor_swapped = a1 == b2 || a1.contains(&b2) || b2.contains(&a1);
    let patient_swapped = b1 == a2 || b1.contains(&a2) || a2.contains(&b1);
    actor_swapped && patient_swapped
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
        );
        if tok.len() >= 2 {
            let has_upper_mid = tok
                .chars()
                .enumerate()
                .any(|(ci, ch)| ch.is_uppercase() && (idx > 0 || ci > 0));
            let is_code_id = tok.starts_with('#')
                || (tok.chars().any(|c| c.is_ascii_alphabetic())
                    && tok.chars().any(|c| c.is_ascii_digit()))
                || (prev_is_id_noun && tok.chars().any(|c| c.is_ascii_digit()));
            if is_code_id || (has_upper_mid && !STOPWORDS_EN_PT.contains(&low.as_str())) {
                out.push(low.clone());
            }
        } else if tok.len() == 1
            && prev_is_id_noun
            && tok.chars().all(|c| c.is_ascii_alphanumeric())
        {
            out.push(format!("{prev_low}:{low}"));
        }
        prev_low = low;
    }
    out
}

fn has_antonym_pair(p_stems: &[String], h_stems: &[String]) -> bool {
    let p_set: HashSet<&str> = p_stems.iter().map(String::as_str).collect();
    let h_set: HashSet<&str> = h_stems.iter().map(String::as_str).collect();
    for (a, b) in ANTONYMS.iter().chain(V93_EXTRA_ANTONYMS.iter()) {
        let sa = stem_content_en_pt(a);
        let sb = stem_content_en_pt(b);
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
    let c_words: HashSet<String> = tokenize_folded_words(clause).into_iter().collect();
    let h_words: HashSet<String> = tokenize_folded_words(hypothesis).into_iter().collect();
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
    let has_slot = |ws: &HashSet<String>, group_idx: usize| -> bool {
        SIBLING_SLOTS[group_idx].iter().any(|w| ws.contains(*w))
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

/// Extract canonical 12-dim structural reasoning vector shared between `Noul` and `semantic_v93`.
pub fn extract_pair_structural_features(
    premise: &str,
    hypothesis: &str,
) -> [f64; NUM_STRUCTURAL_REL_FEATURES] {
    let mut f = [0.0f64; NUM_STRUCTURAL_REL_FEATURES];
    let clauses = split_clauses(premise);
    let h_neg = analyze_clause_negation(hypothesis);
    let h_stems = content_stems(hypothesis);
    let h_set: HashSet<&str> = h_stems.iter().map(String::as_str).collect();

    let mut active_clauses: Vec<&ClauseSpan> = clauses.iter().filter(|c| !c.superseded).collect();
    if active_clauses.is_empty() && !clauses.is_empty() {
        active_clauses.push(&clauses[clauses.len() - 1]);
    }

    let mut best_recall = 0.0f64;
    let mut best_clause_neg_xor = false;
    let mut any_antonym = false;
    let mut any_factual_overlap = false;
    let mut any_nonfactual_overlap = false;
    let mut any_corr_overlap = false;
    let mut best_bigram = 0.0f64;

    for cl in &active_clauses {
        if has_topic_entity_conflict(&cl.text, hypothesis) {
            continue;
        }
        let p_stems = content_stems(&cl.text);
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
        if has_antonym_pair(&p_stems, &h_stems) {
            any_antonym = true;
        }
        if p_stems.len() >= 2 && h_stems.len() >= 2 {
            let p_bi: HashSet<(&str, &str)> = p_stems
                .windows(2)
                .map(|w| (w[0].as_str(), w[1].as_str()))
                .collect();
            let h_bi: Vec<(&str, &str)> = h_stems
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

    let role_swap = active_clauses
        .iter()
        .any(|c| detect_role_swap(&c.text, hypothesis));
    let (qty_ent, qty_con) = compare_quantities(
        &active_clauses
            .iter()
            .filter(|c| !has_topic_entity_conflict(&c.text, hypothesis))
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join(". "),
        hypothesis,
    );

    let p_all_words: HashSet<String> = active_clauses
        .iter()
        .flat_map(|c| tokenize_folded_words(&c.text))
        .collect();
    let p_entities: HashSet<String> = active_clauses
        .iter()
        .flat_map(|c| extract_named_entities(&c.text))
        .collect();
    let h_entities = extract_named_entities(hypothesis);
    let named_entity_disjoint = !role_swap
        && !h_entities.is_empty()
        && !p_entities.is_empty()
        && h_entities
            .iter()
            .all(|e| !p_entities.contains(e) && !p_all_words.contains(e));
    let topic_disjoint = !active_clauses.is_empty()
        && active_clauses
            .iter()
            .all(|c| has_topic_entity_conflict(&c.text, hypothesis));
    let entity_disjoint = named_entity_disjoint || topic_disjoint;

    // Temporal conflict: explicit deadline / before-after inversion.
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
    let clauses = split_clauses(raw_state);
    let prop_decl = normalize_question_to_statement(proposition);
    let h_stems: HashSet<String> = content_stems(&prop_decl).into_iter().collect();
    let h_neg = analyze_clause_negation(proposition);

    // Also compute multi-clause in-premise bound check (ceiling vs actual across separate clauses)
    let joined_active = clauses
        .iter()
        .filter(|c| !c.superseded)
        .map(|c| c.text.as_str())
        .collect::<Vec<_>>()
        .join(". ");
    let (joint_qty_ent, joint_qty_con) = compare_quantities(&joined_active, &prop_decl);

    let neural_per_clause: Vec<[f64; 3]> = repr
        .and_then(|m| {
            if m.spec.v93.is_some() {
                let texts: Vec<&str> = clauses.iter().map(|c| c.text.as_str()).collect();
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
    let mut active_quantities: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut all_clause_quantities: BTreeMap<String, Vec<f64>> = BTreeMap::new();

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
    let mut union_factual_stems: HashSet<String> = HashSet::new();
    let mut any_entity_mismatch = false;
    let mut any_entity_match = false;
    let mut max_matching_factual_overlap = 0usize;
    let mut max_nonfactual_overlap = 0usize;

    for (idx, cl) in clauses.iter().enumerate() {
        let c_words = tokenize_folded_words(&cl.text);
        let c_stems: HashSet<String> = content_stems(&cl.text).into_iter().collect();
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
            strip_reporting_prefix(&cl.text)
        } else {
            cl.text.clone()
        };
        let sf = extract_pair_structural_features(&inner_text, proposition);
        let inner_stems: HashSet<String> = content_stems(&inner_text).into_iter().collect();
        let mut effective_stems = inner_stems.clone();
        if has_pronoun_anaphora && cl.is_factual {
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

        // Track multi-clause numeric inconsistencies across factual + reported claims.
        for q in extract_quantities(&inner_text) {
            let allow_qty = cl.is_factual || cl.source == EvidenceSourceTag::ReportedClaim;
            if !allow_qty {
                continue;
            }
            all_clause_quantities
                .entry(q.canonical_unit.clone())
                .or_default()
                .push(q.value);
            if !q.context_stems.is_empty() {
                let mut key_parts: Vec<String> = q
                    .context_stems
                    .iter()
                    .filter(|s| h_stems.contains(*s))
                    .cloned()
                    .collect();
                key_parts.sort();
                if !key_parts.is_empty() {
                    let key = format!("{}:{}", q.canonical_unit, key_parts.join("+"));
                    active_quantities.entry(key).or_default().push(q.value);
                }
            }
        }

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
                || (used_neural && cl.text.contains('"') && sf[7] >= 0.95 && sf[9] >= 0.60))
        {
            // Protect unambiguous quoted/structural matches from spurious neural contradiction flips.
            pe = pe.max(0.80);
            pc = pc.min(0.14);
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
            union_factual_stems.extend(effective_stems.iter().cloned());
        } else if overlap > max_nonfactual_overlap {
            max_nonfactual_overlap = overlap;
        }

        if matches!(
            cl.source,
            EvidenceSourceTag::ConditionalHypothetical | EvidenceSourceTag::Hedged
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
            || (max_matching_factual_overlap == 0 && t.pe.max(t.pc) >= 0.72);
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
            if t.pe > t.pc
                && (t.pe >= 0.39
                    || (t.best_recall >= 0.60 && !t.has_struct_conflict && t.neg_match_h))
            {
                factual_support_clauses.push((t.idx, t.pe));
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

    // Multi-clause union coreference support for purely structural mode (`en-pos-2`), or when neural confirms polarity.
    if !h_stems.is_empty()
        && factual_contra_clauses.is_empty()
        && h_stems.iter().all(|s| union_factual_stems.contains(s))
        && best_matching_recall >= 0.45
        && (!used_neural || (best_ent >= 0.44 && best_con < 0.35))
    {
        best_ent = best_ent.max(0.76);
        best_con = best_con.min(0.18);
    }

    // Check unresolved multi-clause internal contradiction.
    let prop_has_qty = !extract_quantities(proposition).is_empty()
        || h_stems.iter().any(|s| {
            matches!(
                s.as_str(),
                "exceed"
                    | "limit"
                    | "total"
                    | "amount"
                    | "valor"
                    | "taxa"
                    | "fee"
                    | "weight"
                    | "peso"
                    | "temp"
                    | "temperatur"
                    | "balance"
                    | "saldo"
                    | "quota"
                    | "latenc"
                    | "delay"
                    | "atras"
                    | "praz"
                    | "time"
                    | "hor"
                    | "dia"
            )
        });
    let mut qty_internal_conflict = active_quantities.values().any(|vals| {
        if vals.len() < 2 {
            return false;
        }
        let min_v = vals.iter().copied().fold(f64::INFINITY, f64::min);
        let max_v = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (max_v - min_v) > (max_v.abs() * 0.01).max(1e-6)
    });
    if !qty_internal_conflict && prop_has_qty {
        qty_internal_conflict = all_clause_quantities.values().any(|vals| {
            if vals.len() < 2 {
                return false;
            }
            let min_v = vals.iter().copied().fold(f64::INFINITY, f64::min);
            let max_v = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            (max_v - min_v) > (max_v.abs() * 0.01).max(1e-6)
        });
    }
    if !qty_internal_conflict {
        if joint_qty_ent && !joint_qty_con {
            best_ent = best_ent.max(0.88);
            best_con *= 0.20;
        } else if joint_qty_con {
            best_con = best_con.max(0.88);
            best_ent *= 0.20;
            detected_conflict = ConflictKind::Quantity;
        }
    }

    let any_struct_conflict = tmps
        .iter()
        .any(|t| !t.entity_blocked && (t.has_struct_conflict || t.has_antonym));
    let union_all_covered =
        !h_stems.is_empty() && h_stems.iter().all(|s| union_factual_stems.contains(s));
    if !joint_qty_ent
        && !joint_qty_con
        && h_stems.len() >= 3
        && best_matching_recall < 0.50
        && !union_all_covered
        && !any_struct_conflict
        && max_matching_factual_overlap > 0
    {
        if best_ent < 0.88 {
            best_ent = best_ent.min(0.45);
        }
        if best_con < 0.88 {
            best_con = best_con.min(0.45);
        }
    }

    let clause_pair_conflict =
        !factual_support_clauses.is_empty() && !factual_contra_clauses.is_empty();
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
        && (entity_blocked || (max_matching_factual_overlap == 0 && max_nonfactual_overlap > 0));

    // Aggregate clean 3-way distribution across active factual clauses (or all clauses if none factual).
    let (agg_pe, agg_pc, agg_pn) = if best_ent == 0.0 && best_con == 0.0 {
        if let Some(first) = slots.first() {
            (
                first.entail_score,
                first.contradict_score,
                first.neutral_score,
            )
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
    fn test_role_swap_en_and_pt() {
        assert!(detect_role_swap("Alice paid Bob", "Bob paid Alice"));
        assert!(detect_role_swap(
            "Ana transferiu para Carlos",
            "Carlos transferiu para Ana"
        ));
        assert!(!detect_role_swap("Alice paid Bob", "Alice paid Bob"));
    }

    #[test]
    fn test_quantities_units_and_comparators() {
        let (ent, con) = compare_quantities("The order total is $180", "Order exceeds $150");
        assert!(ent && !con);
        let (ent2, con2) = compare_quantities("The package weighs 2 kg", "Weight is under 1500 g");
        assert!(!ent2 && con2);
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
}
