//! Compact bilingual concept lexicon (V8.6).
//!
//! Lexical overlap cannot generalise: "charged twice" and "a payment processed
//! more than once" share no token, so a sparse matcher cannot see that they mean
//! the same thing. Adding a transformer is not an option — the minimal runtime
//! must stay ONNX-free and cheap — so this module provides the smallest thing
//! that actually transfers: a curated table of *concepts* with English and
//! Brazilian Portuguese surface forms.
//!
//! Two properties matter:
//!
//! * **deterministic** — a fixed table, no learned parameters, no I/O;
//! * **bilingual by construction** — "cobrado duas vezes" and "charged twice"
//!   both expand to `c:charge` + `c:duplicate`, which is what makes cross-language
//!   transfer measurable without a translation API.
//!
//! The table is deliberately small and domain-anchored (support, banking,
//! commerce, incidents). It is a vocabulary resource, not a knowledge base: it
//! never decides anything on its own, it only makes two descriptions comparable.

use crate::intent_representation::fold_text;
use std::collections::{BTreeMap, BTreeSet};

/// One concept and the surface forms that activate it. Phrases are matched on
/// folded text with word boundaries.
struct Concept {
    id: &'static str,
    terms: &'static [&'static str],
    phrases: &'static [&'static str],
}

const CONCEPTS: &[Concept] = &[
    Concept {
        id: "charge",
        terms: &[
            "charge",
            "charged",
            "charges",
            "payment",
            "payments",
            "paid",
            "pay",
            "billing",
            "billed",
            "transaction",
            "debit",
            "debited",
            "invoice",
            "statement",
            "cobranca",
            "cobrado",
            "cobrar",
            "pagamento",
            "pagar",
            "fatura",
            "extrato",
            "transacao",
            "debito",
        ],
        phrases: &["took money", "taken money", "went through"],
    },
    Concept {
        id: "duplicate",
        terms: &[
            "twice",
            "double",
            "duplicated",
            "duplicate",
            "repeated",
            "again",
            "duas",
            "dobro",
            "duplicado",
            "duplicada",
            "repetido",
            "repetida",
            "novamente",
        ],
        phrases: &["more than once", "two times", "two charges", "duas vezes"],
    },
    Concept {
        id: "refund",
        terms: &[
            "refund",
            "refunded",
            "reimbursement",
            "reimburse",
            "chargeback",
            "estorno",
            "reembolso",
            "devolucao",
            "devolver",
        ],
        phrases: &["money back", "give back"],
    },
    Concept {
        id: "missing",
        terms: &[
            "missing", "absent", "never", "late", "delayed", "delay", "pending", "atraso",
            "atrasado", "atrasada", "pendente", "falta", "faltando", "nunca",
        ],
        phrases: &[
            "not arrived",
            "has not arrived",
            "never arrived",
            "did not arrive",
            "not received",
            "nao chegou",
            "nao recebi",
            "nao caiu",
        ],
    },
    Concept {
        id: "card",
        terms: &[
            "card", "cards", "plastic", "cartao", "cartoes", "credito", "debito",
        ],
        phrases: &[],
    },
    Concept {
        id: "blocked",
        terms: &[
            "blocked",
            "block",
            "frozen",
            "freeze",
            "stolen",
            "lost",
            "bloqueado",
            "bloqueada",
            "congelado",
            "congelada",
            "perdido",
            "perdida",
            "roubado",
            "roubada",
        ],
        phrases: &["stopped working", "cannot use", "nao funciona"],
    },
    Concept {
        id: "login",
        terms: &[
            "login",
            "authenticate",
            "authentication",
            "password",
            "signin",
            "credential",
            "acesso",
            "senha",
            "autenticacao",
            "entrar",
            "logar",
        ],
        phrases: &[
            "sign in",
            "log in",
            "locked out",
            "cannot log in",
            "nao consigo entrar",
        ],
    },
    Concept {
        id: "account",
        terms: &[
            "account", "accounts", "profile", "conta", "contas", "perfil", "usuario",
        ],
        phrases: &[],
    },
    Concept {
        id: "transfer",
        terms: &[
            "transfer",
            "transfers",
            "wire",
            "remittance",
            "ted",
            "doc",
            "pix",
            "envio",
            "transferencia",
            "transferir",
        ],
        phrases: &[],
    },
    Concept {
        id: "limit",
        terms: &[
            "limit",
            "limits",
            "limite",
            "limites",
            "spending",
            "withdrawal",
            "saque",
            "teto",
            "maximum",
        ],
        phrases: &[],
    },
    Concept {
        id: "subscription",
        terms: &[
            "subscription",
            "subscribe",
            "plan",
            "assinatura",
            "assinar",
            "plano",
            "mensalidade",
        ],
        phrases: &[],
    },
    Concept {
        id: "cancel",
        terms: &[
            "cancel",
            "cancelled",
            "canceled",
            "cancelar",
            "cancelamento",
            "stop",
        ],
        phrases: &["stop the"],
    },
    Concept {
        id: "delivery",
        terms: &[
            "delivery",
            "deliver",
            "shipping",
            "shipment",
            "entregar",
            "entrega",
            "envio",
            "rastreamento",
            "tracking",
        ],
        phrases: &[],
    },
    Concept {
        id: "address",
        terms: &["address", "endereco", "zip", "cep", "residence"],
        phrases: &[],
    },
    Concept {
        id: "fee",
        terms: &[
            "fee",
            "fees",
            "tarifa",
            "taxa",
            "juros",
            "interest",
            "surcharge",
            "encargo",
        ],
        phrases: &[],
    },
    Concept {
        id: "fraud",
        terms: &[
            "fraud",
            "fraudulent",
            "unauthorized",
            "suspicious",
            "fraude",
            "suspeita",
            "nao autorizado",
        ],
        phrases: &["did not authorize", "nao reconheco"],
    },
    Concept {
        id: "failure",
        terms: &[
            "fail", "failed", "failing", "failure", "error", "errors", "broken", "crash",
            "crashes", "crashing", "erro", "falha", "falhou", "quebrado", "travando", "travou",
        ],
        phrases: &["not working", "stopped working", "nao funciona"],
    },
    Concept {
        id: "order",
        terms: &[
            "order", "orders", "purchase", "pedido", "pedidos", "compra", "checkout", "basket",
            "carrinho",
        ],
        phrases: &[],
    },
    Concept {
        id: "customer",
        terms: &[
            "customer",
            "customers",
            "client",
            "cliente",
            "clientes",
            "user",
            "usuario",
        ],
        phrases: &[],
    },
    Concept {
        id: "outage",
        terms: &[
            "outage",
            "down",
            "unavailable",
            "offline",
            "queda",
            "fora",
            "indisponivel",
        ],
        phrases: &["not available", "fora do ar"],
    },
    Concept {
        id: "slow",
        terms: &[
            "slow", "slowness", "latency", "lento", "lentidao", "demora", "demorado",
        ],
        phrases: &[],
    },
    Concept {
        id: "security",
        terms: &[
            "security",
            "breach",
            "leak",
            "vulnerability",
            "seguranca",
            "vazamento",
            "vulnerabilidade",
        ],
        phrases: &[],
    },
    Concept {
        id: "data",
        terms: &["data", "database", "record", "dados", "registro", "banco"],
        phrases: &[],
    },
    Concept {
        id: "installation",
        terms: &[
            "install",
            "installation",
            "setup",
            "configure",
            "instalar",
            "instalacao",
            "configurar",
            "configuracao",
        ],
        phrases: &[],
    },
    Concept {
        id: "permission",
        terms: &[
            "permission",
            "permissions",
            "access",
            "authorization",
            "permissao",
            "autorizacao",
            "acesso",
        ],
        phrases: &["access denied", "sem permissao"],
    },
    Concept {
        id: "billing_cycle",
        terms: &[
            "monthly",
            "annual",
            "cycle",
            "mensal",
            "anual",
            "ciclo",
            "vencimento",
        ],
        phrases: &[],
    },
    Concept {
        id: "duplicate_account",
        terms: &["duplicate", "duplicado"],
        phrases: &["two accounts", "duas contas"],
    },
    Concept {
        id: "wrong_item",
        terms: &[
            "wrong",
            "incorrect",
            "errado",
            "errada",
            "incorreto",
            "troca",
            "exchange",
        ],
        phrases: &[],
    },
    Concept {
        id: "damaged",
        terms: &[
            "damaged",
            "broken",
            "defective",
            "danificado",
            "defeito",
            "quebrado",
        ],
        phrases: &[],
    },
    Concept {
        id: "tracking",
        terms: &[
            "tracking",
            "track",
            "status",
            "rastreio",
            "rastreamento",
            "acompanhar",
        ],
        phrases: &[],
    },
    Concept {
        id: "app",
        terms: &[
            "app",
            "application",
            "site",
            "website",
            "sistema",
            "aplicativo",
            "plataforma",
        ],
        phrases: &[],
    },
    Concept {
        id: "human",
        terms: &[
            "human",
            "agent",
            "attendant",
            "person",
            "humano",
            "atendente",
            "pessoa",
        ],
        phrases: &["speak to someone", "falar com alguem"],
    },
    Concept {
        id: "cancellation_fee",
        terms: &["penalty", "multa", "penalidade"],
        phrases: &[],
    },
    Concept {
        id: "authorization",
        terms: &[
            "approve",
            "approval",
            "authorize",
            "autorizar",
            "aprovacao",
            "aprovar",
        ],
        phrases: &[],
    },
    Concept {
        id: "reversal",
        terms: &[
            "reversal", "revert", "undo", "reverter", "desfazer", "estornar",
        ],
        phrases: &[],
    },
    Concept {
        id: "incompatible",
        terms: &[
            "incompatible",
            "mismatch",
            "versao",
            "version",
            "compatibilidade",
            "incompativel",
        ],
        phrases: &[],
    },
    Concept {
        id: "incident",
        terms: &[
            "incident",
            "incidente",
            "severity",
            "gravidade",
            "impacto",
            "impact",
        ],
        phrases: &[],
    },
    Concept {
        id: "duplicate_charge",
        terms: &[],
        phrases: &[
            "charged twice",
            "cobrado duas vezes",
            "double charge",
            "cobranca duplicada",
        ],
    },
    Concept {
        id: "dismissive_blame",
        terms: &[
            "rude",
            "dismissive",
            "blame",
            "blaming",
            "fault",
            "grosseiro",
            "grosseira",
            "culpa",
            "culpando",
            "ignora",
            "desrespeito",
        ],
        phrases: &["not our fault", "stop emailing", "nao e nossa culpa"],
    },
    Concept {
        id: "declined_unresolved",
        terms: &[
            "unresolved",
            "declined",
            "refused",
            "denied",
            "rejected",
            "recusado",
            "recusada",
            "negado",
            "negada",
            "sem solucao",
        ],
        phrases: &[
            "no refund",
            "sem estorno",
            "nao resolvido",
            "wait until next month",
        ],
    },
];

/// Folded term (single token) -> concept ids.
fn term_index() -> &'static std::collections::HashMap<&'static str, Vec<&'static str>> {
    use std::sync::OnceLock;
    static INDEX: OnceLock<std::collections::HashMap<&'static str, Vec<&'static str>>> =
        OnceLock::new();
    INDEX.get_or_init(|| {
        let mut index: std::collections::HashMap<&'static str, Vec<&'static str>> =
            std::collections::HashMap::new();
        for concept in CONCEPTS {
            for term in concept.terms {
                index.entry(term).or_default().push(concept.id);
            }
        }
        index
    })
}

/// Folded multi-word phrase -> concept ids.
fn phrase_index() -> &'static BTreeMap<&'static str, Vec<&'static str>> {
    use std::sync::OnceLock;
    static INDEX: OnceLock<BTreeMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut index: BTreeMap<&'static str, Vec<&'static str>> = BTreeMap::new();
        for concept in CONCEPTS {
            for phrase in concept.phrases {
                index.entry(phrase).or_default().push(concept.id);
            }
        }
        index
    })
}

/// `true` when `needle` appears in `haystack` on word boundaries.
///
/// V8.6 built `" {phrase} "` strings for every phrase on every call (about forty
/// allocations per text) and joined the words into a padded haystack. Matching
/// with boundary checks is allocation-free and equivalent.
fn contains_phrase(haystack: &str, needle: &str) -> bool {
    let mut from = 0usize;
    while let Some(offset) = haystack[from..].find(needle) {
        let start = from + offset;
        let before_ok = start == 0
            || !haystack[..start]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric);
        let end = start + needle.len();
        let after_ok = end >= haystack.len()
            || !haystack[end..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric);
        if before_ok && after_ok {
            return true;
        }
        from = start + needle.chars().next().map(char::len_utf8).unwrap_or(1);
        if from >= haystack.len() {
            break;
        }
    }
    false
}

/// One pass over a text: surface words, activated concepts and the words that a
/// phrase already consumed.
fn analyze_folded(folded: &str) -> (Vec<&str>, BTreeSet<&'static str>, BTreeSet<&str>) {
    let words: Vec<&str> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect();
    let mut concepts: BTreeSet<&'static str> = BTreeSet::new();
    let mut consumed: BTreeSet<&str> = BTreeSet::new();
    for word in &words {
        if let Some(ids) = term_index().get(word) {
            concepts.extend(ids.iter().copied());
        }
    }
    for (phrase, ids) in phrase_index() {
        if contains_phrase(folded, phrase) {
            concepts.extend(ids.iter().copied());
            for word in phrase.split(' ') {
                consumed.insert(word);
            }
        }
    }
    // "charged twice" also carries the generic charge concept, so a description
    // written as "a payment processed more than once" still aligns.
    if concepts.contains("duplicate_charge") {
        concepts.insert("charge");
        concepts.insert("duplicate");
    }
    (words, concepts, consumed)
}

/// Concepts activated by a text, in deterministic order.
pub fn concepts(text: &str) -> BTreeSet<&'static str> {
    let folded = fold_text(text);
    analyze_folded(&folded).1
}

/// Expanded matching tokens: the surface tokens plus one `c:<concept>` token per
/// activated concept. Consumers compare these sets instead of raw words.
pub fn expanded_tokens(text: &str) -> Vec<String> {
    let folded = fold_text(text);
    let (words, concepts, consumed) = analyze_folded(&folded);
    let mut out: Vec<String> = words
        .into_iter()
        .filter(|word| !consumed.contains(word))
        .map(str::to_string)
        .collect();
    for concept in concepts {
        out.push(format!("c:{concept}"));
    }
    out
}

/// `true` when the two texts share at least one concept, used by callers that
/// want a cheap semantic relatedness gate instead of a score.
pub fn related(a: &str, b: &str) -> bool {
    let left = concepts(a);
    let right = concepts(b);
    !left.is_disjoint(&right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_and_portuguese_activate_the_same_concepts() {
        let english = concepts("the customer was charged twice after checkout");
        let portuguese = concepts("o cliente foi cobrado duas vezes depois do checkout");
        for concept in ["charge", "duplicate", "customer"] {
            assert!(english.contains(concept), "{english:?}");
            assert!(portuguese.contains(concept), "{portuguese:?}");
        }
    }

    #[test]
    fn descriptions_and_requests_share_concepts_without_shared_words() {
        let query = concepts("charged twice for the same order");
        let description = concepts("A payment processed more than once");
        assert!(query.contains("charge"));
        assert!(description.contains("charge"));
        assert!(query.contains("duplicate"));
        assert!(description.contains("duplicate"));
        assert!(related(
            "charged twice for the same order",
            "A payment processed more than once"
        ));
    }

    #[test]
    fn negation_is_not_swallowed_by_a_related_concept() {
        // "refund arrived" and "refund did not arrive" share the refund concept;
        // the missing concept is what distinguishes them.
        let arrived = concepts("the refund arrived");
        let missing = concepts("the refund did not arrive");
        assert!(arrived.contains("refund") && missing.contains("refund"));
        assert!(!arrived.contains("missing"));
        assert!(missing.contains("missing"));
    }

    #[test]
    fn phrases_need_word_boundaries() {
        assert!(!concepts("catalog info for users").contains("login"));
        assert!(concepts("i cannot log in").contains("login"));
    }

    #[test]
    fn expansion_is_deterministic() {
        assert_eq!(
            expanded_tokens("duplicate charge on my card"),
            expanded_tokens("duplicate charge on my card")
        );
    }
}
