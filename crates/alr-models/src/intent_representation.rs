//! Lightweight zero-ONNX semantic intent & proposition structure extractor (§6, §7, §8).
//!
//! Distinguishes linguistic structures that flat bag-of-n-grams conflates in both English and PT-BR:
//! * Command/desire negation (`"do not cancel my transfer"`) vs valid negative-outcome incident
//!   reports (`"my refund is not showing up"`, `"i do not recognize this charge"`).
//! * Quoted, reported, counterfactual, and hypothetical framing (`"the audit asks whether to..."`).
//! * Contrastive clauses (`"not X, actually Y"` / `"não X, na verdade Y"`).
//! * Uncertainty/hedging, conditional guards, internal contradictions, and multi-intent requests.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntentPolarity {
    Affirmative,
    ActionNegated,
    OutcomeNegationReport,
    ConditionalOrHypothetical,
    InformationalQuestion,
    MixedOrContrastive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntentModality {
    ImperativeOrRequest,
    IncidentReport,
    Inquiry,
    Hypothetical,
    QuotedOrReported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemporalAnchor {
    Immediate,
    Past,
    Future,
    Recurring,
    Unspecified,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntentRepresentation {
    pub normalized_text: String,
    pub action: Option<String>,
    pub target: Option<String>,
    pub polarity: IntentPolarity,
    pub modality: IntentModality,
    pub temporal_anchor: TemporalAnchor,
    pub conditions: Vec<String>,
    pub is_quoted_or_hypothetical: bool,
    pub is_multi_intent: bool,
    pub has_internal_contradiction: bool,
    pub uncertainty_signals: Vec<String>,
    pub negated_actions: Vec<String>,
    pub active_clause: String,
    pub confidence_dampener: f64,
}

/// Fold case and common Latin accents for EN + PT-BR intent analysis.
pub fn fold_text(input: &str) -> String {
    if input.is_ascii() {
        return input.to_ascii_lowercase();
    }
    let mut out = String::with_capacity(input.len());
    // ASCII-only lowercasing leaves uppercase accented letters untouched:
    // "NÃO CANCELE" used to become "NÃo cancele", hiding the negator.
    // Unicode lowercasing also handles mixed-case text and uppercase accents.
    let mut after_latin_letter = false;
    for low in input.chars().flat_map(char::to_lowercase) {
        // Copy/paste and OCR can produce canonically decomposed Latin accents.
        // Ignore combining accents only after Latin letters; leave marks in
        // other scripts untouched rather than altering their semantics.
        if ('\u{0300}'..='\u{036f}').contains(&low) && after_latin_letter {
            continue;
        }
        let mapped = match low {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            _ => low,
        };
        out.push(mapped);
        after_latin_letter = mapped.is_ascii_alphabetic();
    }
    out
}

fn tokenize_words_ref(norm: &str) -> Vec<&str> {
    norm.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .collect()
}

fn canonical_action(tok: &str) -> Option<&'static str> {
    match tok {
        "cancel" | "canceled" | "cancelled" | "cancelling" | "cancelar" | "cancele" | "abort"
        | "abortar" => Some("cancel"),
        "refund" | "refunded" | "reembolsar" | "reembolse" | "reembolso" | "estornar"
        | "estorne" | "estorno" | "reverse" | "reverter" => Some("refund"),
        "freeze" | "froze" | "block" | "blocked" | "bloquear" | "bloqueie" | "congelar"
        | "lock" | "close" | "fechar" | "encerrar" => Some("block"),
        "transfer" | "transferir" | "transfira" | "wire" | "pix" | "send" | "enviar" => {
            Some("transfer")
        }
        "delete" | "drop" | "remove" | "excluir" | "exclua" | "deletar" | "apagar" | "wipe"
        | "alter" | "alterar" | "altere" | "touch" | "mexer" | "archive" | "arquivar" => {
            Some("delete")
        }
        "charge" | "charged" | "cobrar" | "cobrado" | "bill" => Some("charge"),
        "activate" | "ativar" | "ative" | "enable" | "habilitar" => Some("activate"),
        "update" | "change" | "atualizar" | "atualize" | "trocar" => Some("update"),
        "approve" | "aprovar" | "aprove" | "approved" | "aprovado" | "authorize" | "autorizar"
        | "authorized" | "autorizado" => Some("approve"),
        "explain" | "explicar" | "explique" | "check" | "verificar" | "verifique" | "confira"
        | "consultar" | "consulte" | "inspect" | "compare" | "track" | "acompanhar"
        | "acompanhe" | "report" | "reportar" | "reporte" | "dispute" | "contestar"
        | "conteste" | "issue" | "abrir" | "abra" => Some("inspect"),
        "export" | "download" | "baixar" | "exportar" | "extrair" => Some("export"),
        "upgrade" | "raise" | "bump" | "increase" | "aumentar" | "elevar" | "eleve" => {
            Some("increase")
        }
        "lower" | "reduce" | "reduzir" | "reduza" | "baixar_limite" => Some("decrease"),
        "renew" | "refill" | "renovar" | "renove" | "prorrogar" | "prorrogue" => Some("renew"),
        "repair" | "fix" | "consertar" | "conserte" | "reparar" => Some("repair"),
        "reschedule" | "shift" | "postpone" | "remarcar" | "adiar" | "reagendar" => {
            Some("reschedule")
        }
        "reserve" | "book" | "reservar" | "agendar" => Some("reserve"),
        _ => None,
    }
}

fn canonical_target(tok: &str) -> Option<&'static str> {
    match tok {
        "card" | "cartao" | "debit" | "credit" | "visa" | "mastercard" => Some("card"),
        "transfer" | "transferencia" | "wire" | "pix" | "payment" | "pagamento" => Some("transfer"),
        "refund" | "reembolso" | "estorno" => Some("refund"),
        "charge" | "cobranca" | "fee" | "taxa" | "transaction" | "transacao" | "statement"
        | "fatura" => Some("charge"),
        "account" | "conta" => Some("account"),
        "pin" | "senha" | "password" => Some("pin"),
        "order" | "pedido" | "invoice" => Some("order"),
        "limit" | "limite" => Some("limit"),
        "baggage" | "luggage" | "suitcase" | "mala" | "bagagem" => Some("baggage"),
        "prescription" | "medication" | "medicine" | "receita" | "medicamento" => {
            Some("prescription")
        }
        "deductible" | "franquia" | "coparticipacao" => Some("deductible"),
        "toll" | "transponder" | "pedagio" | "tag" => Some("toll"),
        "charger" | "ev" | "eletroposto" | "carregador" => Some("ev_charger"),
        "transcript" | "diploma" | "historico" => Some("transcript"),
        "roaming" => Some("roaming"),
        "nda" | "confidencialidade" | "sigilo" => Some("nda"),
        "hidrometro" => Some("water_meter"),
        _ => None,
    }
}

fn is_negator(tok: &str) -> bool {
    matches!(
        tok,
        "not"
            | "no"
            | "never"
            | "dont"
            | "don't"
            | "do_not"
            | "didnt"
            | "didn't"
            | "wont"
            | "won't"
            | "cant"
            | "can't"
            | "cannot"
            | "wasnt"
            | "wasn't"
            | "isnt"
            | "isn't"
            | "haven't"
            | "havent"
            | "hasnt"
            | "hasn't"
            | "shouldnt"
            | "shouldn't"
            | "wouldnt"
            | "wouldn't"
            | "nao"
            | "nunca"
            | "jamais"
            | "nem"
            | "sem"
            | "ninguem"
    )
}

fn is_outcome_report_verb(tok: &str) -> bool {
    matches!(
        tok,
        "showing"
            | "show"
            | "arrive"
            | "arrived"
            | "received"
            | "receive"
            | "recognize"
            | "recognise"
            | "recongize"
            | "recognised"
            | "recognized"
            | "remember"
            | "remembered"
            | "made"
            | "went"
            | "authorize"
            | "authorise"
            | "authorised"
            | "reconheco"
            | "recebi"
            | "chegou"
            | "aparece"
            | "apareceu"
            | "work"
            | "working"
            | "funciona"
            | "funcionando"
            | "accepted"
            | "accept"
            | "aceito"
            | "completed"
            | "complete"
            | "concluido"
            | "settled"
            | "deposited"
            | "cleared"
            | "approved"
            | "aprovado"
            | "reflected"
            | "matched"
            | "processed"
            | "processado"
            | "processada"
            | "authorized"
            | "autorizado"
            | "autorizada"
            | "concluida"
            | "aceita"
            | "activated"
            | "ativado"
            | "ativada"
            | "delivered"
            | "entregue"
            | "credited"
            | "creditado"
    )
}

/// Extract structured semantic representation from an arbitrary EN or PT-BR utterance.
pub fn extract_intent_representation(raw: &str) -> IntentRepresentation {
    let raw_trimmed = raw.trim();
    let norm = fold_text(raw_trimmed);
    let words_len_ge_4 = norm
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .take(4)
        .count()
        >= 4;

    // 1. Detect contrast clause ("not X, actually Y" / "nao X, quero Y" / "rather than X, Y")
    let contrast_markers = [
        ", actually ",
        ", instead ",
        " instead of ",
        ", rather ",
        " rather than ",
        ", but ",
        " mas ",
        ", porem ",
        ", na verdade ",
        ", apenas ",
        " ao inves de ",
    ];
    let mut active_clause_slice: &str = norm.as_str();
    let mut pre_contrast_slice: &str = "";
    for prefix in ["rather than ", "instead of ", "em vez de ", "ao inves de "] {
        if let Some(after) = norm.strip_prefix(prefix) {
            if let Some(comma) = after.find(',') {
                pre_contrast_slice = after[..comma].trim();
                active_clause_slice = after[comma + 1..].trim();
                break;
            }
        }
    }
    if pre_contrast_slice.is_empty() {
        for m in contrast_markers {
            if let Some(pos) = norm.find(m) {
                pre_contrast_slice = &norm[..pos];
                active_clause_slice = norm[pos + m.len()..].trim();
                break;
            }
        }
    }

    // 2. Quoted or reported speech framing
    let quoted_markers = [
        "he said",
        "she said",
        "customer said",
        "they wrote",
        "the guide says",
        "example:",
        "for instance",
        "as an example",
        "someone asked",
        "ele disse",
        "ela disse",
        "o cliente disse",
        "no manual diz",
        "por exemplo",
        "como exemplo",
        "\"\"",
    ];
    let has_quoted_clause = if !raw_trimmed.contains(['"', '\u{201c}', '\u{201d}']) {
        false
    } else {
        let normalized_quotes: std::borrow::Cow<'_, str> =
            if raw_trimmed.contains(['\u{201c}', '\u{201d}']) {
                std::borrow::Cow::Owned(raw_trimmed.replace(['\u{201c}', '\u{201d}'], "\""))
            } else {
                std::borrow::Cow::Borrowed(raw_trimmed)
            };
        let mut in_q = false;
        let mut start_q = 0usize;
        let mut found = false;
        for (idx, ch) in normalized_quotes.char_indices() {
            if ch == '"' {
                if !in_q {
                    in_q = true;
                    start_q = idx + ch.len_utf8();
                } else {
                    let span = normalized_quotes[start_q..idx].trim();
                    if span.split_whitespace().count() >= 2 {
                        found = true;
                        break;
                    }
                    in_q = false;
                }
            }
        }
        found
    };
    let quoted_hit = quoted_markers.iter().any(|m| norm.contains(m));
    let is_quoted = (has_quoted_clause && words_len_ge_4) || quoted_hit;

    // 3. Conditions and hypothetical markers (strict word boundary on leading character)
    let mut conditions = Vec::new();
    for cond_kw in [
        "if ", "unless ", "suppose ", "what if ", "se ", "caso ", "supondo ",
    ] {
        let mut search_from = 0usize;
        while let Some(rel) = norm[search_from..].find(cond_kw) {
            let pos = search_from + rel;
            let boundary_ok = pos == 0
                || !norm[..pos]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric());
            if boundary_ok {
                let tail = norm[pos..].chars().take(64).collect::<String>();
                conditions.push(tail.trim().to_string());
                break;
            }
            search_from = pos + cond_kw.len();
        }
    }
    let hyp_markers = [
        "hypothetically",
        "what happens if",
        "would happen if",
        "just wondering",
        "theoretical",
        "in theory",
        "suppose ",
        "what if",
        "would there be",
        "hipoteticamente",
        "o que acontece se",
        "teria alguma taxa se",
        "em teoria",
        "so por curiosidade",
        "duvida geral",
    ];
    let is_hypothetical = hyp_markers.iter().any(|m| norm.contains(m));

    // 4. Uncertainty / hedging signals
    let hedge_terms = [
        "maybe",
        "perhaps",
        "possibly",
        "not sure",
        "unsure",
        "unclear",
        "might",
        "could be a",
        "could be an",
        "could be pending",
        "could be delayed",
        "either",
        "don't know yet",
        "dont know yet",
        ", don't know",
        ", dont know",
        "don't know whether",
        "dont know whether",
        "don't know if",
        "dont know if",
        "talvez",
        "quem sabe",
        "nao sei se",
        ", nao sei",
        "nao sei ainda",
        "em duvida",
        "ou talvez",
        "indeciso",
    ];
    let mut uncertainty_signals = Vec::new();
    for h in hedge_terms {
        if norm.contains(h) {
            uncertainty_signals.push(h.to_string());
        }
    }

    // 5. Temporal anchor
    let temporal_anchor = if norm.contains("right now")
        || norm.contains("immediately")
        || norm.contains("agora")
        || norm.contains("imediato")
        || norm.contains("urgente")
    {
        TemporalAnchor::Immediate
    } else if norm.contains("yesterday")
        || norm.contains("last week")
        || norm.contains("ontem")
        || norm.contains("semana passada")
        || norm.contains("earlier")
    {
        TemporalAnchor::Past
    } else if norm.contains("tomorrow")
        || norm.contains("next week")
        || norm.contains("amanha")
        || norm.contains("proxima semana")
        || norm.contains("eventually")
    {
        TemporalAnchor::Future
    } else if norm.contains("always")
        || norm.contains("every month")
        || norm.contains("sempre")
        || norm.contains("todo mes")
    {
        TemporalAnchor::Recurring
    } else {
        TemporalAnchor::Unspecified
    };

    // 6. Negation scoping over active_clause and pre-contrast clause + double negation detection
    let active_words = tokenize_words_ref(active_clause_slice);
    let mut action: Option<&'static str> = None;
    let mut target: Option<&'static str> = None;
    let mut negated_actions: Vec<&'static str> = Vec::new();
    let mut has_command_negation = false;
    let mut has_outcome_negation = false;
    let mut double_negation_positive = false;

    let mut actions_found: Vec<&'static str> = Vec::new();
    let mut targets_found: Vec<&'static str> = Vec::new();

    for (i, &w) in active_words.iter().enumerate() {
        if let Some(t) = canonical_target(w) {
            if !targets_found.contains(&t) {
                targets_found.push(t);
            }
            if target.is_none() {
                target = Some(t);
            }
        }
        let start = i.saturating_sub(3);
        let neg_cnt = active_words[start..i]
            .iter()
            .filter(|pw| is_negator(pw))
            .count();

        if let Some(act) = canonical_action(w) {
            if !actions_found.contains(&act) {
                actions_found.push(act);
            }
            if neg_cnt >= 2 {
                double_negation_positive = true;
                if action.is_none() {
                    action = Some(act);
                }
            } else if neg_cnt == 1 {
                let prev_want = i > 0
                    && matches!(
                        active_words[i - 1],
                        "want"
                            | "to"
                            | "quiero"
                            | "quero"
                            | "please"
                            | "por"
                            | "do"
                            | "nao"
                            | "not"
                    );
                let prev_det = i > 0
                    && matches!(
                        active_words[i - 1],
                        "a" | "an"
                            | "this"
                            | "that"
                            | "strange"
                            | "extra"
                            | "duplicate"
                            | "unrecognized"
                            | "unrecognised"
                            | "uma"
                            | "essa"
                            | "esta"
                            | "dupla"
                    );
                let has_epistemic_before = active_words[start..i].iter().any(|&pw| {
                    matches!(
                        pw,
                        "recognize"
                            | "recognise"
                            | "recongize"
                            | "remember"
                            | "know"
                            | "reconheco"
                            | "recebi"
                            | "recebeu"
                            | "received"
                            | "chegou"
                            | "caiu"
                            | "apareceu"
                    )
                });
                let is_noun_ref_charge = matches!(act, "charge" | "transfer" | "refund")
                    && (prev_det || has_epistemic_before);
                let is_passive_participle = matches!(
                    w,
                    "charged" | "cobrado" | "approved" | "aprovado" | "authorized" | "autorizado"
                );
                let is_inability_report = active_words[start..i].iter().any(|&pw| {
                    matches!(
                        pw,
                        "cant"
                            | "can't"
                            | "cannot"
                            | "couldnt"
                            | "couldn't"
                            | "didnt"
                            | "didn't"
                            | "wasnt"
                            | "wasn't"
                            | "isnt"
                            | "isn't"
                            | "havent"
                            | "haven't"
                            | "hasnt"
                            | "hasn't"
                            | "wont"
                            | "won't"
                    )
                }) || active_words[start..i].windows(2).any(|w| {
                    matches!(
                        w,
                        ["did", "not"]
                            | ["could", "not"]
                            | ["was", "not"]
                            | ["were", "not"]
                            | ["would", "not"]
                            | ["have", "not"]
                            | ["has", "not"]
                            | ["will", "not"]
                    )
                }) || norm.contains("nao consigo")
                    || norm.contains("nao consegui")
                    || norm.contains("nao pude");
                if is_noun_ref_charge {
                    if action.is_none() {
                        action = Some(act);
                    }
                } else if is_inability_report
                    || (matches!(act, "charge" | "approve") && !prev_want && is_passive_participle)
                {
                    has_outcome_negation = true;
                    if action.is_none() {
                        action = Some(act);
                    }
                } else {
                    has_command_negation = true;
                    negated_actions.push(act);
                }
            } else if action.is_none() {
                action = Some(act);
            }
        } else if is_outcome_report_verb(w) && neg_cnt == 1 {
            has_outcome_negation = true;
        }
    }

    // Whole-clause double negation (handles >=4 token gaps, excluding negative concord "nao ... nem" / "nao ... nunca" / "neither ... nor").
    let double_neg_markers = [
        "no way i will not",
        "not say not to",
        "not true that i don't",
        "never denied that",
        "cannot avoid",
        "nothing preventing us from not",
        "nao tem como nao",
        "nao posso deixar de",
        "nao da para nao",
        "nao ha duvida de que nao",
        "nao posso negar que",
        "nao existe impedimento para nao",
        "unresolved",
    ];
    let is_explicit_double_neg = double_neg_markers.iter().any(|m| norm.contains(m));
    let pt_trailing_nao_concord = active_words.len() >= 3
        && active_words.last() == Some(&"nao")
        && active_words[..active_words.len() - 1]
            .iter()
            .filter(|pw| is_negator(pw) && **pw != "sem")
            .count()
            == 1
        && !is_explicit_double_neg;
    let has_negative_concord = pt_trailing_nao_concord
        || (!is_explicit_double_neg
            && (norm.contains(" nem ")
                || norm.contains(" nor ")
                || norm.contains("neither ")
                || norm.contains("de jeito nenhum")
                || norm.contains("de forma alguma")
                || norm.contains("em hipotese alguma")
                || norm.contains("under no circumstances")
                || (norm.contains("nao ")
                    && (norm.contains(" nenhum")
                        || norm.contains(" nada")
                        || norm.contains(" nunca")
                        || norm.contains(" jamais")))
                || (norm.contains("nunca ") && norm.contains(" nenhum"))
                || (norm.contains("never ") && norm.contains(" any "))));
    let neg_count_clause = active_words
        .iter()
        .filter(|pw| is_negator(pw) && **pw != "sem")
        .count();
    let multi_neg_clause = pre_contrast_slice.is_empty()
        && !has_negative_concord
        && ((neg_count_clause >= 2
            && !norm.contains("keep it active")
            && !norm.contains("keep active")
            && !norm.contains("mantenha ativ")
            && !(norm.contains("cancel") && norm.contains("do not cancel")))
            || is_explicit_double_neg);
    if multi_neg_clause && conditions.is_empty() {
        double_negation_positive = true;
        has_command_negation = false;
        negated_actions.clear();
    }

    // Check explicit desire/imperative negation without blanket-blocking incident verbs like
    // "don't recognise" or "never made" (general scoped verbs are already caught above).
    let cmd_neg_phrases = [
        "i don't want",
        "i dont want",
        "do not want to",
        "don't want to",
        "never asked to",
        "no need to ",
        "not asking to ",
        "not asking you to ",
        "stop trying to ",
        "stop reversing",
        "avoid ",
        "cease ",
        "refrain from ",
        "nao quero",
        "nao precisa",
        "nao cancele",
        "nao bloqueie",
        "nao estorne",
        "nao altere",
        "nunca cancele",
        "nunca exclua",
        "jamais ",
        "evite ",
    ];
    let explicit_cmd_neg = if pre_contrast_slice.is_empty() {
        cmd_neg_phrases.iter().any(|p| norm.contains(p)) && !double_negation_positive
    } else {
        cmd_neg_phrases
            .iter()
            .any(|p| active_clause_slice.contains(p))
            && !double_negation_positive
    };
    if explicit_cmd_neg && !has_outcome_negation {
        has_command_negation = true;
    }

    // 7. Contradiction & Multi-intent detection
    let mut contradictions = 0usize;
    let has_and_also = norm.contains(" and also ")
        || norm.contains(" both ")
        || norm.contains(" e tambem ")
        || norm.contains(" alem disso ");
    let mut is_multi_intent = (actions_found.len() >= 2
        && has_and_also
        && pre_contrast_slice.is_empty())
        || (targets_found.len() >= 2 && actions_found.len() >= 2 && pre_contrast_slice.is_empty());

    if pre_contrast_slice.is_empty() {
        let cancel_aff_word = active_words.iter().enumerate().any(|(i, &w)| {
            canonical_action(w) == Some("cancel")
                && active_words[i.saturating_sub(3)..i]
                    .iter()
                    .all(|pw| !is_negator(pw))
        });
        let keep_active = norm.contains("keep it active")
            || norm.contains("keep active")
            || norm.contains("mantenha ativ");
        if (cancel_aff_word && keep_active)
            || (cancel_aff_word && negated_actions.contains(&"cancel"))
        {
            contradictions += 1;
        }
    }
    let approve_and_reject =
        (norm.contains("approve") || norm.contains("aprovado") || norm.contains("aprove"))
            && (norm.contains("reject")
                || norm.contains("rejeite")
                || norm.contains("recuse")
                || norm.contains("reprovado"));
    let true_and_false = ((norm.contains("is true") || norm.contains(" true "))
        && (norm.contains("is false") || norm.contains(" false ")))
        || (norm.contains("passed") && norm.contains("failed"))
        || (norm.contains("completed") && norm.contains("failed"))
        || (norm.contains("succeeded") && norm.contains("failed"))
        || (norm.contains("verified") && norm.contains("unverified"))
        || (norm.contains("paid") && norm.contains("unpaid"))
        || (norm.contains("pago") && norm.contains("em aberto"));
    if approve_and_reject || true_and_false {
        contradictions += 1;
    }
    let has_internal_contradiction = contradictions > 0;
    if has_internal_contradiction {
        is_multi_intent = false;
    }

    let is_info_q = (norm.starts_with("how do ")
        || norm.starts_with("what is ")
        || norm.starts_with("can i ")
        || norm.starts_with("como ")
        || norm.starts_with("qual ")
        || norm.ends_with('?'))
        && (is_hypothetical || norm.contains("policy") || norm.contains("regra"));

    let modality = if is_quoted {
        IntentModality::QuotedOrReported
    } else if is_hypothetical {
        IntentModality::Hypothetical
    } else if is_info_q {
        IntentModality::Inquiry
    } else if has_outcome_negation || temporal_anchor == TemporalAnchor::Past {
        IntentModality::IncidentReport
    } else {
        IntentModality::ImperativeOrRequest
    };

    let polarity = if has_internal_contradiction || !pre_contrast_slice.is_empty() {
        IntentPolarity::MixedOrContrastive
    } else if !conditions.is_empty() || is_hypothetical {
        IntentPolarity::ConditionalOrHypothetical
    } else if has_command_negation {
        IntentPolarity::ActionNegated
    } else if has_outcome_negation {
        IntentPolarity::OutcomeNegationReport
    } else if is_info_q {
        IntentPolarity::InformationalQuestion
    } else {
        IntentPolarity::Affirmative
    };

    let mut dampener = 1.0f64;
    if has_internal_contradiction {
        dampener *= 0.25;
    }
    if has_command_negation {
        dampener *= 0.30;
    }
    if is_quoted || is_hypothetical {
        dampener *= 0.35;
    }
    if is_multi_intent {
        dampener *= 0.40;
    }
    if !uncertainty_signals.is_empty() {
        dampener *= 0.45;
    }
    if !conditions.is_empty() && modality == IntentModality::ImperativeOrRequest {
        dampener *= 0.65;
    }

    let active_clause = active_clause_slice.to_string();
    IntentRepresentation {
        normalized_text: norm,
        action: action.map(str::to_string),
        target: target.map(str::to_string),
        polarity,
        modality,
        temporal_anchor,
        conditions,
        is_quoted_or_hypothetical: is_quoted || is_hypothetical,
        is_multi_intent,
        has_internal_contradiction,
        uncertainty_signals,
        negated_actions: negated_actions.into_iter().map(str::to_string).collect(),
        active_clause,
        confidence_dampener: dampener.clamp(0.05, 1.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_command_negation_from_negative_incident_report() {
        let neg_cmd = extract_intent_representation("Please do not cancel my bank transfer");
        assert_eq!(neg_cmd.polarity, IntentPolarity::ActionNegated);
        assert!(neg_cmd.confidence_dampener < 0.5);

        let pt_neg_cmd = extract_intent_representation("Não cancele meu cartão agora");
        assert_eq!(pt_neg_cmd.polarity, IntentPolarity::ActionNegated);

        let incident =
            extract_intent_representation("My refund is still not showing up after five days");
        assert_eq!(incident.polarity, IntentPolarity::OutcomeNegationReport);
        assert!(incident.confidence_dampener > 0.8);

        let double_neg = extract_intent_representation("I cannot not cancel this duplicate card");
        assert_ne!(double_neg.polarity, IntentPolarity::ActionNegated);
    }

    #[test]
    fn uppercase_accented_portuguese_preserves_negation_and_action() {
        let lower = extract_intent_representation("Não cancele meu cartão agora");
        let upper = extract_intent_representation("NÃO CANCELE MEU CARTÃO AGORA");
        let mixed = extract_intent_representation("NãO CaNcElE meu CaRtÃo agora");

        for actual in [&upper, &mixed] {
            assert_eq!(actual.normalized_text, lower.normalized_text);
            assert_eq!(actual.polarity, IntentPolarity::ActionNegated);
            assert_eq!(actual.polarity, lower.polarity);
            assert_eq!(actual.negated_actions, lower.negated_actions);
            assert_eq!(actual.target, lower.target);
            assert_eq!(actual.confidence_dampener, lower.confidence_dampener);
        }
        assert!(upper.negated_actions.contains(&"cancel".to_string()));
    }

    #[test]
    fn upper_and_mixed_case_accented_tokens_are_folded_consistently() {
        assert_eq!(
            fold_text("NÃO AUTORIZE A TRANSFERÊNCIA"),
            "nao autorize a transferencia"
        );
        assert_eq!(
            fold_text("AÇÃO, INFORMAÇÕES, ÚLTIMO, ÊXITO"),
            "acao, informacoes, ultimo, exito"
        );
        assert_eq!(
            fold_text("DON'T CANCEL MY CARTÃO"),
            "don't cancel my cartao"
        );
        assert_eq!(fold_text("áàâãä ÁÀÂÃÄ çÇ ñÑ"), "aaaaa aaaaa cc nn");
        assert_eq!(
            fold_text("NA\u{0303}O CANCELE MEU CARTA\u{0303}O"),
            "nao cancele meu cartao"
        );
        assert_eq!(fold_text("I\u{0307}STANBUL"), "istanbul");
        assert_eq!(
            extract_intent_representation("NA\u{0303}O CANCELE MEU CARTA\u{0303}O").polarity,
            IntentPolarity::ActionNegated
        );
    }

    #[test]
    fn detects_hypothetical_quoted_contrastive_and_contradictory_utterances() {
        let hyp = extract_intent_representation(
            "Hypothetically, what happens if someone cancels a transfer twice?",
        );
        assert!(hyp.is_quoted_or_hypothetical);

        let contra = extract_intent_representation(
            "Cancel my card right now but keep it active and do not cancel it",
        );
        assert!(contra.has_internal_contradiction);

        let contrast = extract_intent_representation(
            "Do not block my card, instead check my statement balance",
        );
        assert_eq!(contrast.polarity, IntentPolarity::MixedOrContrastive);
        assert_eq!(contrast.action.as_deref(), Some("inspect"));
    }
}
