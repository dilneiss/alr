//! A bounded proof of agreement between two explicitly named documents.
//!
//! This proves matching recorded terms, not the truth or legal effectiveness
//! of those terms. Different wording, missing sources, and ambiguous statements
//! are not treated as contradictions. No neural probability is synthesized.
use crate::noul_v93::fold_ascii_lower;

#[derive(Debug)]
pub(crate) struct ConsistencyQuery {
    topic: Vec<String>,
    sources: [Vec<String>; 2],
}

pub(crate) struct Document<'a> {
    pub excerpt: &'a str,
    pub uri: Option<&'a str>,
    pub subject: Option<&'a str>,
    pub trusted: bool,
}

fn words(text: &str) -> Vec<String> {
    fold_ascii_lower(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn article(w: &str) -> bool {
    matches!(w, "the" | "a" | "an" | "o" | "os" | "as")
}

fn unsafe_term(w: &str) -> bool {
    matches!(
        w,
        "not"
            | "no"
            | "never"
            | "without"
            | "unless"
            | "if"
            | "when"
            | "might"
            | "may"
            | "could"
            | "would"
            | "maybe"
            | "allegedly"
            | "previously"
            | "formerly"
            | "yesterday"
            | "tomorrow"
            | "draft"
            | "proposed"
            | "either"
            | "or"
            | "but"
            | "except"
            | "terminated"
            | "terminates"
            | "cancelled"
            | "canceled"
            | "cancels"
            | "prohibited"
            | "forbidden"
            | "revoked"
            | "denied"
            | "rejected"
            | "invalid"
            | "suspended"
            | "and"
            | "nao"
            | "nunca"
            | "sem"
            | "se"
            | "caso"
            | "quando"
            | "talvez"
            | "poderia"
            | "anteriormente"
            | "ontem"
            | "amanha"
            | "rascunho"
            | "proposto"
            | "ou"
            | "mas"
            | "exceto"
            | "cancelado"
            | "cancelada"
            | "revogado"
            | "revogada"
            | "proibido"
            | "proibida"
            | "suspenso"
            | "suspensa"
            | "e"
    )
}

fn anchor(w: &str) -> String {
    // Normalize only unambiguous unit inflections. Arbitrary stemming can
    // conflate distinct entities and predicates.
    match w {
        "days" => "day",
        "weeks" => "week",
        "months" => "month",
        "years" => "year",
        "hours" => "hour",
        "minutes" => "minute",
        "dias" => "dia",
        "semanas" => "semana",
        "meses" => "mes",
        "anos" => "ano",
        "horas" => "hora",
        "minutos" => "minuto",
        _ => w,
    }
    .to_owned()
}

pub(crate) fn parse(query: &str) -> Option<ConsistencyQuery> {
    let lower = query.trim().trim_end_matches(['?', '.']).to_lowercase();
    let (topic, names, connector) = [
        (" is consistent across ", " and "),
        (" é consistente entre ", " e "),
    ]
    .into_iter()
    .find_map(|(marker, connector)| lower.split_once(marker).map(|(a, b)| (a, b, connector)))?;
    let (left, right) = names.split_once(connector)?;
    if right.contains(connector) || !topic.chars().all(|ch| ch.is_alphanumeric() || ch == ' ') {
        return None;
    }
    let topic: Vec<_> = words(topic).into_iter().filter(|w| !article(w)).collect();
    if !(2..=10).contains(&topic.len()) || topic.iter().any(|w| unsafe_term(w)) {
        return None;
    }
    let source = |s: &str| -> Option<Vec<String>> {
        if s.contains(['"', '\'', ':', ';', '\n', ',', '?', '.']) {
            return None;
        }
        let ws: Vec<_> = words(s).into_iter().filter(|w| !article(w)).collect();
        (!(ws.is_empty() || ws.len() > 6 || ws.iter().any(|w| unsafe_term(w)))).then_some(ws)
    };
    let sources = [source(left)?, source(right)?];
    if sources[0] == sources[1]
        || matches_name(&sources[0], &sources[1])
        || matches_name(&sources[1], &sources[0])
    {
        return None;
    }
    Some(ConsistencyQuery {
        topic: topic.iter().map(|w| anchor(w)).collect(),
        sources,
    })
}

/// Exact name tokens in order, permitting intervening title words. The last
/// token must be the same head, so `agreement` never matches `agreement draft`.
fn matches_name(title: &[String], name: &[String]) -> bool {
    if title.last() != name.last() || title.len() > name.len() + 3 {
        return false;
    }
    let mut next = 0;
    for w in title {
        if name.get(next) == Some(w) {
            next += 1;
        }
    }
    next == name.len()
}

fn mentions(tokens: &[String], name: &[String]) -> bool {
    (0..tokens.len()).any(|i| {
        (name.len()..=name.len() + 3).any(|len| {
            tokens
                .get(i..i + len)
                .is_some_and(|span| matches_name(span, name))
        })
    })
}

fn topic_in_statement(topic: &[String], body: &str) -> bool {
    let tokens: Vec<_> = words(body)
        .into_iter()
        .filter(|w| !article(w) && !matches!(w.as_str(), "for" | "of" | "de" | "por" | "para"))
        .map(|w| anchor(&w))
        .collect();
    if tokens.starts_with(topic) {
        return true;
    }
    // The only allowed reordering is an explicit number + duration unit
    // modifier, expressed as a complement after the nominal phrase. Keep
    // every other word in order and require the topic at the start of the body.
    let number = |w: &str| {
        w.chars().all(|ch| ch.is_ascii_digit())
            || matches!(
                w,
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
                    | "um"
                    | "dois"
                    | "tres"
                    | "quatro"
                    | "cinco"
                    | "seis"
                    | "sete"
                    | "oito"
                    | "nove"
                    | "dez"
                    | "onze"
                    | "doze"
            )
    };
    let duration = |w: &str| {
        matches!(
            w,
            "day"
                | "week"
                | "month"
                | "year"
                | "hour"
                | "minute"
                | "dia"
                | "semana"
                | "mes"
                | "ano"
                | "hora"
                | "minuto"
        )
    };
    if topic.len() < 4 || topic.iter().filter(|w| number(w)).count() != 1 {
        return false;
    }
    for i in 1..topic.len() - 2 {
        if number(&topic[i]) && duration(&topic[i + 1]) {
            let mut reordered = topic[..i].to_vec();
            reordered.extend_from_slice(&topic[i + 2..]);
            reordered.extend_from_slice(&topic[i..i + 2]);
            return tokens.starts_with(&reordered);
        }
    }
    false
}

fn statement(text: &str) -> Option<(Vec<String>, String)> {
    let text = text.trim().trim_end_matches('.');
    if text.contains([
        '"', '\'', '\u{201c}', '\u{201d}', '\u{2019}', '\u{00ab}', '\u{00bb}', ';', ':', '\n',
        '\r', ',', '!', '?', '(', ')',
    ]) {
        return None;
    }
    // Keep decimal punctuation exact; reject multiple sentences.
    let bytes = text.as_bytes();
    if bytes.iter().enumerate().any(|(i, b)| {
        *b == b'.'
            && !(i > 0
                && i + 1 < bytes.len()
                && bytes[i - 1].is_ascii_digit()
                && bytes[i + 1].is_ascii_digit())
    }) {
        return None;
    }
    let parts: Vec<_> = text.split_whitespace().collect();
    let verb = parts.iter().position(|w| {
        matches!(
            fold_ascii_lower(w).as_str(),
            "provides"
                | "confirms"
                | "states"
                | "specifies"
                | "records"
                | "lists"
                | "sets"
                | "estabelece"
                | "confirma"
                | "declara"
                | "registra"
                | "especifica"
        )
    })?;
    if verb == 0 || verb > 9 || verb + 1 >= parts.len() {
        return None;
    }
    let title: Vec<_> = words(&parts[..verb].join(" "))
        .into_iter()
        .filter(|w| !article(w))
        .collect();
    if title.iter().any(|w| unsafe_term(w)) {
        return None;
    }
    let body = parts[verb + 1..].join(" ").to_lowercase();
    if words(&body).iter().any(|w| unsafe_term(w))
        || crate::noul_evidence::has_normative_condition(&body)
    {
        return None;
    }
    Some((title, body))
}

/// Return the two distinct records only for a complete, exact agreement proof.
/// An additional mention of either source that cannot be bound unambiguously
/// invalidates the proof rather than being silently ignored.
pub(crate) fn prove(query: &ConsistencyQuery, docs: &[Document<'_>]) -> Option<[usize; 2]> {
    let mut found: [Option<(usize, String)>; 2] = [None, None];
    for (index, doc) in docs.iter().enumerate() {
        let tokens = words(doc.excerpt);
        let hit = [
            mentions(&tokens, &query.sources[0]),
            mentions(&tokens, &query.sources[1]),
        ];
        let slot = match hit {
            [true, false] => 0,
            [false, true] => 1,
            [false, false] => continue,
            [true, true] => return None,
        };
        if !doc.trusted
            || doc.uri.is_none_or(str::is_empty)
            || doc.subject.is_none_or(str::is_empty)
            || found[slot].is_some()
        {
            return None;
        }
        let (name, body) = statement(doc.excerpt)?;
        if !matches_name(&name, &query.sources[slot]) || !topic_in_statement(&query.topic, &body) {
            return None;
        }
        found[slot] = Some((index, body));
    }
    let [(a, left), (b, right)] = [found[0].take()?, found[1].take()?];
    (left == right && docs[a].uri != docs[b].uri && docs[a].subject == docs[b].subject)
        .then_some([a, b])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc<'a>(excerpt: &'a str, uri: &'a str) -> Document<'a> {
        Document {
            excerpt,
            uri: Some(uri),
            subject: Some("machine-17"),
            trusted: true,
        }
    }

    #[test]
    fn exact_agreement_requires_distinct_named_documents() {
        let query=parse("Annual 30 day inspection is consistent across the maintenance manual and the operating guide").unwrap();
        let a = "The maintenance manual specifies annual inspection for 30 days at facility A17.";
        let b = "The operating guide confirms annual inspection for 30 days at facility A17.";
        assert_eq!(
            prove(&query, &[doc(a, "manual"), doc(b, "guide")]),
            Some([0, 1])
        );
        assert_eq!(
            prove(&query, &[doc(b, "guide"), doc(a, "manual")]),
            Some([1, 0])
        );
        assert!(prove(&query, &[doc(a, "manual")]).is_none());
        assert!(prove(&query, &[doc(a, "same"), doc(b, "same")]).is_none());
        for other in ["The operating guide confirms annual inspection for 31 days at facility A17.","The operating guide does not confirm annual inspection for 30 days at facility A17.","The operating guide confirms annual inspection for 30 days at facility B29.","The operating guide confirms annual inspection for 30 days at facility A17 if approved.","The operating guide confirms annual inspection for 30 days at facility A17. Actually, the inspection was cancelled."] {
            assert!(prove(&query,&[doc(a,"manual"),doc(other,"guide")]).is_none(),"{other}");
        }
        assert!(prove(
            &query,
            &[
                doc(a, "manual"),
                doc(b, "guide"),
                doc(
                    "The operating guide requires a different schedule.",
                    "guide2"
                )
            ]
        )
        .is_none());
        let mut wrong = doc(b, "guide");
        wrong.subject = Some("machine-29");
        assert!(prove(&query, &[doc(a, "manual"), wrong]).is_none());
        let mut untrusted = doc(b, "guide");
        untrusted.trusted = false;
        assert!(prove(&query, &[doc(a, "manual"), untrusted]).is_none());
    }

    #[test]
    fn portuguese_and_exact_quantity_punctuation() {
        let q = parse("Limite diário é consistente entre o manual e o regulamento").unwrap();
        assert_eq!(
            prove(
                &q,
                &[
                    doc("O manual estabelece limite diário de 1.5 kg.", "a"),
                    doc("O regulamento confirma limite diário de 1.5 kg.", "b")
                ]
            ),
            Some([0, 1])
        );
        assert!(prove(
            &q,
            &[
                doc("O manual estabelece limite diário de 1.5 kg.", "a"),
                doc("O regulamento confirma limite diário de 15 kg.", "b")
            ]
        )
        .is_none());
        assert!(parse("Limit is consistent across the manual and the manual").is_none());
        assert!(parse("Limit is not consistent across the manual and the guide").is_none());
    }

    #[test]
    fn captured_contract_renewal_word_order_is_supported() {
        let query = parse(
            "Automatic twelve month renewal is consistent across the master agreement and the addendum",
        )
        .unwrap();
        let msa = "The Master Services Agreement provides automatic renewal for twelve months with 30 days notice.";
        let addendum = "The regional addendum confirms automatic renewal for twelve months with 30 days notice.";
        assert_eq!(
            prove(&query, &[doc(msa, "msa"), doc(addendum, "addendum")]),
            Some([0, 1])
        );
        let conflicting =
            "The regional addendum confirms automatic renewal for six months with 60 days notice.";
        assert!(prove(&query, &[doc(msa, "msa"), doc(conflicting, "addendum")]).is_none());
    }
}
