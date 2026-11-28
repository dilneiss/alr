//! Entity-independent learning (V4 Phase 9).
//!
//! V3 showed prototype learning following entity names instead of intent. These
//! tests pin the required behaviour: the label must follow what is being asked,
//! not who is asking or which identifier appears.
//!
//! They are deliberately excluded from any security path: masking is lossy, and
//! where the identity of an actor matters (authorization) the raw tokens are the
//! signal.

use alr_models::learner::{mask_entities, LabeledExample, PrototypeLearner};

fn learner(examples: &[(&str, &str)]) -> PrototypeLearner {
    let mut learner = PrototypeLearner::new().with_min_similarity(0.0);
    let labeled: Vec<LabeledExample> = examples
        .iter()
        .map(|(text, label)| LabeledExample::new(*text, *label))
        .collect();
    learner.fit_fresh(&labeled);
    learner
}

#[test]
fn person_names_do_not_decide_the_intent() {
    let l = learner(&[
        ("Alice requests a refund.", "refund"),
        ("Bob requests account access.", "account_access"),
    ]);
    // Same people, swapped intents.
    assert_eq!(l.predict("Bob requests a refund.").label, "refund");
    assert_eq!(
        l.predict("Alice requests account access.").label,
        "account_access"
    );
    // Unseen people with the same intents.
    assert_eq!(l.predict("Carol requests a refund.").label, "refund");
    assert_eq!(
        l.predict("Dave requests account access.").label,
        "account_access"
    );
}

#[test]
fn order_identifiers_do_not_decide_the_intent() {
    let l = learner(&[
        ("order ORD-1111 was delivered damaged", "damaged_delivery"),
        ("order ORD-2222 has not arrived", "late_delivery"),
    ]);
    assert_eq!(
        l.predict("order ORD-9999 was delivered damaged").label,
        "damaged_delivery"
    );
    assert_eq!(
        l.predict("order ORD-7777 has not arrived").label,
        "late_delivery"
    );
}

#[test]
fn product_company_and_city_names_do_not_decide_the_intent() {
    let l = learner(&[
        (
            "the Mercadinho Sol invoice for São Paulo is wrong",
            "invoice_error",
        ),
        (
            "cancel my subscription for Padaria Trigo Bom",
            "cancellation",
        ),
    ]);
    assert_eq!(
        l.predict("cancel my subscription for Clínica Bem-Estar")
            .label,
        "cancellation"
    );
    assert_eq!(
        l.predict("the Studio Pilates Ana Lima invoice for Rio is wrong")
            .label,
        "invoice_error"
    );
}

#[test]
fn currency_amounts_and_dates_do_not_decide_the_intent() {
    let l = learner(&[
        (
            "charge of R$ 1.234,56 on 20/10/2026 was duplicated",
            "duplicate_charge",
        ),
        (
            "refund of R$ 99,90 on 05/09/2026 is missing",
            "missing_refund",
        ),
    ]);
    assert_eq!(
        l.predict("charge of R$ 4.000,00 on 01/12/2026 was duplicated")
            .label,
        "duplicate_charge"
    );
    assert_eq!(
        l.predict("refund of R$ 15,00 on 02/02/2026 is missing")
            .label,
        "missing_refund"
    );
}

#[test]
fn masking_is_visible_and_documented_behaviour() {
    // The mask must be inspectable: a debugging session needs to see that the
    // entity was replaced, not silently dropped.
    assert_eq!(
        mask_entities("Alice requests a refund."),
        "ent requests a refund"
    );
    assert_eq!(
        mask_entities("order ORD-98721 for R$ 1.234,56 on 20/10/2026"),
        "order ent for money num on date"
    );
    assert_eq!(
        mask_entities("email ana@example.com or 15% off"),
        "email contact or pct off"
    );
}

#[test]
fn literal_tokens_remain_available_for_security_decisions() {
    // Authorization must never rely on the masked form: two different actors must
    // remain distinguishable in the raw token stream.
    let raw_a: Vec<String> = alr_models::learner::tokenize("authorized deletion by Alice");
    let raw_b: Vec<String> = alr_models::learner::tokenize("authorized deletion by Mallory");
    assert_ne!(raw_a, raw_b);
    assert!(raw_a.contains(&"alice".to_string()));
    assert!(raw_b.contains(&"mallory".to_string()));
}

#[test]
fn masking_does_not_collapse_distinct_intents() {
    // A control: masking must not merge intents that differ by their verb.
    let l = learner(&[
        ("cancel the invoice for Alice", "cancellation"),
        ("send the invoice to Alice", "send_invoice"),
    ]);
    assert_eq!(
        l.predict("cancel the invoice for Bob").label,
        "cancellation"
    );
    assert_eq!(l.predict("send the invoice to Bob").label, "send_invoice");
}
