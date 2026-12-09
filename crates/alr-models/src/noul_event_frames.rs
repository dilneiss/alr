//! Lossless, bounded event frames with explicit participant roles.
//! Original text is retained by the caller; no extracted role licenses an
//! action. Unsupported modality, relative time, anaphora and grammar cannot prove facts.
use super::{
    action_forms, action_participant_name, clause_facts, definite_action_phrase,
    portuguese_action_phrase, portuguese_article_class, recipient_predicate, PT_ACTION_FORMS,
};
use chrono::NaiveDate;

include!("pt_event_morphology.rs");

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EventKey {
    language: Language,
    predicate: &'static str,
    actor: String,
    object: String,
    recipient: Option<String>,
    // Event occurrence date, independent of evidence validity/publication.
    date: Option<NaiveDate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Language {
    English,
    Portuguese,
}

#[derive(Clone, Debug)]
pub(super) struct EventFrame {
    pub(super) key: EventKey,
    pub(super) negated: bool,
}

fn numbered(word: &str) -> bool {
    !word.starts_with('0') && !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit())
}

fn english_participant(words: &[&str], initial: bool) -> Option<String> {
    let (name, number) = if words.last().is_some_and(|w| numbered(w)) {
        (&words[..words.len() - 1], words.last().copied())
    } else {
        (words, None)
    };
    if definite_action_phrase(name, initial) || (initial && definite_action_phrase(name, false)) {
        let base = name[1..].join(" ");
        Some(match number {
            Some(id) => format!("{base} {id}"),
            None => format!("the {base}"),
        })
    } else if number.is_none() && matches!(name, [word] if action_participant_name(word)) {
        Some(name[0].to_string())
    } else {
        None
    }
}

fn portuguese_participant(words: &[&str]) -> Option<String> {
    let (name, number) = if words.last().is_some_and(|w| numbered(w)) {
        (&words[..words.len() - 1], words.last().copied())
    } else {
        (words, None)
    };
    portuguese_action_phrase(name)?;
    // Keep original accents and definite article; no synonym/alias inference.
    Some(match number {
        Some(id) => format!("{} {id}", name.join(" ")),
        None => name.join(" "),
    })
}

fn event(
    language: Language,
    predicate: &'static str,
    actor: String,
    object: String,
    recipient: Option<String>,
    negated: bool,
) -> EventFrame {
    EventFrame {
        key: EventKey {
            language,
            predicate,
            actor,
            object,
            recipient,
            date: None,
        },
        negated,
    }
}

fn english(words: &[&str]) -> Option<EventFrame> {
    let to = words.iter().position(|w| *w == "to");
    let by = words.iter().position(|w| *w == "by");
    let end = by.unwrap_or(words.len());
    let object_end = to.unwrap_or(end);
    let recipient = match to {
        Some(i) if i + 1 < end => Some(english_participant(&words[i + 1..end], false)?),
        Some(_) => return None,
        None => None,
    };
    if let Some(by) = by {
        let i = words[..object_end]
            .iter()
            .position(|w| matches!(*w, "was" | "were"))?;
        let (part, negated) = match &words[i..object_end] {
            ["was" | "were", p] => (*p, false),
            ["was" | "were", "not", p] => (*p, true),
            _ => return None,
        };
        let predicate = action_forms().find_map(|(base, _, p)| (p == part).then_some(base))?;
        if recipient.is_some() && !recipient_predicate(predicate) {
            return None;
        }
        return Some(event(
            Language::English,
            predicate,
            english_participant(&words[by + 1..], false)?,
            english_participant(&words[..i], true)?,
            recipient,
            negated,
        ));
    }
    for (base, past, _) in action_forms() {
        if recipient.is_some() && !recipient_predicate(base) {
            continue;
        }
        for i in 1..object_end {
            let (actor_end, negated) = if words[i] == past {
                (i, false)
            } else if words[i] == base && i >= 3 && words[i - 2..i] == ["did", "not"] {
                (i - 2, true)
            } else {
                continue;
            };
            let Some(actor) = english_participant(&words[..actor_end], true) else {
                continue;
            };
            let Some(object) = english_participant(&words[i + 1..object_end], false) else {
                continue;
            };
            return Some(event(
                Language::English,
                base,
                actor,
                object,
                recipient,
                negated,
            ));
        }
    }
    None
}

fn portuguese(words: &[&str], original: &[&str]) -> Option<EventFrame> {
    // Reuse the existing explicit inflection inventory and agreement checks.
    for &(predicate, active, _, _, _, _) in PT_ACTION_FORMS {
        if let Some(i) = words.iter().position(|w| *w == active) {
            let negated = i > 0 && words[i - 1] == "nao";
            let end = i - usize::from(negated);
            if portuguese_article_class(words[0])? >= 2 {
                return None;
            }
            portuguese_participant(&words[..end])?;
            portuguese_participant(&words[i + 1..])?;
            return Some(event(
                Language::Portuguese,
                predicate,
                portuguese_participant(&original[..end])?,
                portuguese_participant(&original[i + 1..])?,
                None,
                negated,
            ));
        }
    }
    // A corpus-induced regular preterite is admitted only in the simple
    // article + noun (+ numeric ID) active frame. The legacy verb inventory
    // takes precedence. Preserve the exact lemma, not a semantic synonym;
    // do not infer any passive form or an embedded clause from this lexicon.
    let simple_nominal = |tokens: &[&str]| {
        matches!(tokens.len(), 2 | 3)
            && (tokens.len() == 2 || numbered(tokens[2]))
            && portuguese_participant(tokens).is_some()
    };
    let mut learned = None;
    for (i, word) in original.iter().enumerate().skip(1) {
        let Ok(index) = LEARNED_PT_PRETERITES.binary_search_by_key(word, |(active, _)| active)
        else {
            continue;
        };
        let negated = words[i - 1] == "nao";
        let end = i - usize::from(negated);
        if !simple_nominal(&words[..end]) || !simple_nominal(&words[i + 1..]) {
            continue;
        }
        if portuguese_article_class(words[0])? >= 2 || learned.is_some() {
            return None;
        }
        let actor = portuguese_participant(&original[..end])?;
        let object = portuguese_participant(&original[i + 1..])?;
        learned = Some(event(
            Language::Portuguese,
            LEARNED_PT_PRETERITES[index].1,
            actor,
            object,
            None,
            negated,
        ));
    }
    if learned.is_some() {
        return learned;
    }
    let i = words.iter().position(|w| matches!(*w, "foi" | "foram"))?;
    let negated = i > 0 && words[i - 1] == "nao";
    let end = i - usize::from(negated);
    let class = portuguese_article_class(words[0])?;
    if words[i] != if class >= 2 { "foram" } else { "foi" } {
        return None;
    }
    let part = *words.get(i + 1)?;
    let article = match *words.get(i + 2)? {
        "pelo" => "o",
        "pela" => "a",
        "pelos" => "os",
        "pelas" => "as",
        _ => return None,
    };
    let predicate = PT_ACTION_FORMS.iter().find_map(|&(b, _, m, f, mp, fp)| {
        ([m, f, mp, fp][usize::from(class)] == part).then_some(b)
    })?;
    let actor: Vec<_> = std::iter::once(article)
        .chain(original[i + 3..].iter().copied())
        .collect();
    let folded_actor: Vec<_> = std::iter::once(article)
        .chain(words[i + 3..].iter().copied())
        .collect();
    portuguese_participant(&folded_actor)?;
    portuguese_participant(&words[..end])?;
    Some(event(
        Language::Portuguese,
        predicate,
        portuguese_participant(&actor)?,
        portuguese_participant(&original[..end])?,
        None,
        negated,
    ))
}

fn iso_day(text: &str) -> Option<NaiveDate> {
    let bytes = text.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes
            .iter()
            .enumerate()
            .any(|(i, b)| i != 4 && i != 7 && !b.is_ascii_digit())
        || text.starts_with("0000")
    {
        return None;
    }
    NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()
}

/// Dated past assertions must not establish observations after the caller's
/// reference day. This check is also applied during proof replay. Do not
/// substitute the machine's current date or an evidence validity date.
pub(super) fn event_dates_in_scope(texts: &[&str], reference_time: Option<&str>) -> bool {
    let mut reference_day = None;
    for text in texts {
        let words: Vec<_> = text.split_whitespace().collect();
        for pair in words.windows(2) {
            if !matches!(pair[0], "on" | "em") {
                continue;
            }
            let token = pair[1].trim_end_matches(['.', ')', ',']);
            if !token.as_bytes().first().is_some_and(u8::is_ascii_digit) || !token.contains('-') {
                continue;
            }
            let Some(date) = iso_day(token) else {
                return false;
            };
            let Some(reference) = reference_day.or_else(|| {
                reference_time
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|t| t.date_naive())
            }) else {
                return false;
            };
            reference_day = Some(reference);
            if date > reference {
                return false;
            }
        }
    }
    true
}

pub(super) fn parse_event(text: &str) -> Option<EventFrame> {
    let text = text.trim();
    let text = text.strip_suffix('.').unwrap_or(text);
    // Accept exactly one terminal ISO calendar date. Other temporal
    // expressions remain unsupported, not silently erased.
    let mut date = None;
    let mut body = text;
    let separator = if !matches!(
        text.split_whitespace().next(),
        Some("O" | "A" | "Os" | "As" | "o" | "a" | "os" | "as")
    ) {
        " on "
    } else {
        " em "
    };
    if let Some((prefix, tail)) = text.rsplit_once(separator) {
        if let Some(day) = iso_day(tail) {
            date = Some(day);
            body = prefix;
        }
    }
    let text = body;
    if text.is_empty()
        || text.len() > 4096
        || !text
            .chars()
            .all(|c| c.is_alphabetic() || c.is_ascii_digit() || c == ' ')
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
    let words: Vec<_> = text.split_whitespace().collect();
    if words.len() > 24 {
        return None;
    }
    let mut frame = if matches!(
        words.first(),
        Some(&"O" | &"A" | &"Os" | &"As" | &"o" | &"a" | &"os" | &"as")
    ) {
        let original = text.to_lowercase();
        let folded = super::fold_text(text);
        let original: Vec<_> = original.split_whitespace().collect();
        let folded: Vec<_> = folded.split_whitespace().collect();
        if original.len() != folded.len() {
            return None;
        }
        portuguese(&folded, &original)
    } else {
        english(&words)
    }?;
    frame.key.date = date;
    Some(frame)
}

impl EventKey {
    pub(super) fn can_precede(&self, effect: &Self) -> bool {
        self.date
            .zip(effect.date)
            .is_none_or(|(cause, effect)| cause <= effect)
    }
    fn participants(&self) -> impl Iterator<Item = &str> {
        [&self.actor, &self.object]
            .into_iter()
            .chain(self.recipient.iter())
            .map(|p| {
                let p = p.as_str();
                ["the ", "o ", "a ", "os ", "as "]
                    .iter()
                    .find_map(|a| p.strip_prefix(a))
                    .unwrap_or(p)
            })
    }

    pub(super) fn numbered_subjects(&self) -> impl Iterator<Item = &str> {
        self.participants().filter(|p| {
            p.rsplit_once(' ')
                .is_some_and(|(kind, id)| !kind.is_empty() && numbered(id))
        })
    }

    pub(super) fn contains_subject(&self, subject: &str) -> bool {
        self.participants().any(|p| p.to_lowercase() == subject)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn voice_and_polarity_preserve_roles() {
        let a = parse_event("The curator sent the letter 123 to Nora").unwrap();
        let b = parse_event("The letter 123 was sent to Nora by the curator").unwrap();
        let c = parse_event("The letter 123 was not sent to Nora by the curator").unwrap();
        let d = parse_event("Nora sent the letter 123 to the curator").unwrap();
        assert_eq!(a.key, b.key);
        assert_eq!(a.key, c.key);
        assert_ne!(a.negated, c.negated);
        assert_ne!(a.key, d.key);
        assert!(a.key.contains_subject("letter 123"));
        assert!(parse_event("The curator might have sent the letter 123 to Nora").is_none());
        assert!(parse_event("The curator sent it to Nora").is_none());
    }
    #[test]
    fn portuguese_numbered_participants() {
        let a = parse_event("O técnico reparou a caixa 632").unwrap();
        let b = parse_event("A caixa 632 foi reparada pelo técnico").unwrap();
        let c = parse_event("A caixa 632 não foi reparada pelo técnico").unwrap();
        assert_eq!(a.key, b.key);
        assert_eq!(a.key, c.key);
        assert!(c.negated);
        assert!(a.key.contains_subject("caixa 632"));
        assert!(parse_event("A caixa 632 foi reparado pelo técnico").is_none());
        assert!(parse_event("O técnico talvez tenha reparado a caixa 632").is_none());
    }

    #[test]
    fn corpus_induced_preterites_preserve_exact_roles_and_scope() {
        let a = parse_event("A bióloga observou o animal 437").unwrap();
        let b = parse_event("A bióloga não observou o animal 437").unwrap();
        let c = parse_event("A bióloga observou o animal 438").unwrap();
        assert_eq!(a.key, b.key);
        assert_ne!(a.negated, b.negated);
        assert_ne!(a.key, c.key);
        assert!(parse_event("A bióloga talvez observou o animal 437").is_none());
        assert!(parse_event("As biólogas observou o animal 437").is_none());
        assert!(parse_event("A bióloga observou o animal 437 e a planta 438").is_none());
        assert!(parse_event("O animal 437 foi observado pela bióloga").is_none());
        assert!(parse_event("A bióloga inventouxyz o animal 437").is_none());
    }
}
