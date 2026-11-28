//! Hierarchical knowledge routing and architectural comparisons (§8).
//!
//! Compares five routing topologies over identical training/calibration/validation sets:
//! 1. `Flat`: single multiclass classifier over all leaf intents.
//! 2. `DomainFirst`: stage-1 domain classifier -> stage-2 local leaf head inside predicted domain.
//! 3. `HierarchicalBayes`: soft top-k domain marginalization `sum_d P(d|x) P(y|d,x)`.
//! 4. `MultiStage`: `MacroGroup -> Domain -> LeafIntent` three-stage tree with OOD gating.
//! 5. `IndependentPerDomain`: isolated domain heads + independent detectors (zero shared weights).

use crate::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use crate::cognitive::ConfusionMatrix;
use crate::open_world::evaluate_ood_separation;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// Explicit hierarchical taxonomy mapping `intent -> domain -> macro_pillar`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaxonomyHierarchy {
    pub name: String,
    pub intent_to_domain: BTreeMap<String, String>,
    pub domain_to_macro: BTreeMap<String, String>,
    pub domain_intents: BTreeMap<String, Vec<String>>,
    pub macro_domains: BTreeMap<String, Vec<String>>,
}

impl TaxonomyHierarchy {
    pub fn from_pairs(
        name: impl Into<String>,
        intent_to_domain: BTreeMap<String, String>,
        domain_to_macro: BTreeMap<String, String>,
    ) -> Self {
        let mut domain_intents: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (intent, dom) in &intent_to_domain {
            domain_intents
                .entry(dom.clone())
                .or_default()
                .push(intent.clone());
        }
        let mut macro_domains: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (dom, mac) in &domain_to_macro {
            macro_domains
                .entry(mac.clone())
                .or_default()
                .push(dom.clone());
        }
        Self {
            name: name.into(),
            intent_to_domain,
            domain_to_macro,
            domain_intents,
            macro_domains,
        }
    }

    /// Official CLINC150 10-domain hierarchy grouped into 4 macro pillars.
    pub fn clinc150_official() -> Self {
        let domains: &[(&str, &str, &[&str])] = &[
            (
                "banking",
                "finance_work",
                &[
                    "freeze_account",
                    "routing",
                    "pin_change",
                    "bill_due",
                    "pay_bill",
                    "account_blocked",
                    "interest_rate",
                    "min_payment",
                    "bill_balance",
                    "transfer",
                    "order_checks",
                    "balance",
                    "spending_history",
                    "transactions",
                    "report_fraud",
                ],
            ),
            (
                "credit_cards",
                "finance_work",
                &[
                    "replacement_card_duration",
                    "expiration_date",
                    "damaged_card",
                    "improve_credit_score",
                    "report_lost_card",
                    "card_declined",
                    "credit_limit_change",
                    "apr",
                    "redeem_rewards",
                    "credit_limit",
                    "rewards_balance",
                    "application_status",
                    "credit_score",
                    "new_card",
                    "international_fees",
                ],
            ),
            (
                "work",
                "finance_work",
                &[
                    "pto_request_status",
                    "next_holiday",
                    "insurance_change",
                    "insurance",
                    "meeting_schedule",
                    "payday",
                    "taxes",
                    "income",
                    "rollover_401k",
                    "pto_balance",
                    "pto_request",
                    "w2",
                    "schedule_meeting",
                    "direct_deposit",
                    "pto_used",
                ],
            ),
            (
                "kitchen_and_dining",
                "daily_life",
                &[
                    "food_last",
                    "confirm_reservation",
                    "how_busy",
                    "ingredients_list",
                    "calories",
                    "nutrition_info",
                    "recipe",
                    "restaurant_reviews",
                    "restaurant_reservation",
                    "meal_suggestion",
                    "restaurant_suggestion",
                    "cancel_reservation",
                    "ingredient_substitution",
                    "cook_time",
                    "accept_reservations",
                ],
            ),
            (
                "home",
                "daily_life",
                &[
                    "what_song",
                    "play_music",
                    "todo_list_update",
                    "reminder",
                    "reminder_update",
                    "calendar_update",
                    "order_status",
                    "update_playlist",
                    "shopping_list",
                    "calendar",
                    "next_song",
                    "order",
                    "todo_list",
                    "shopping_list_update",
                    "smart_home",
                ],
            ),
            (
                "auto_and_commute",
                "mobility_travel",
                &[
                    "current_location",
                    "oil_change_when",
                    "oil_change_how",
                    "uber",
                    "traffic",
                    "tire_pressure",
                    "schedule_maintenance",
                    "gas",
                    "mpg",
                    "distance",
                    "directions",
                    "last_maintenance",
                    "gas_type",
                    "tire_change",
                    "jump_start",
                ],
            ),
            (
                "travel",
                "mobility_travel",
                &[
                    "plug_type",
                    "travel_notification",
                    "translate",
                    "flight_status",
                    "international_visa",
                    "timezone",
                    "exchange_rate",
                    "travel_suggestion",
                    "travel_alert",
                    "vaccines",
                    "lost_luggage",
                    "book_flight",
                    "book_hotel",
                    "carry_on",
                    "car_rental",
                ],
            ),
            (
                "utility",
                "assistant_chat",
                &[
                    "weather",
                    "alarm",
                    "date",
                    "find_phone",
                    "share_location",
                    "timer",
                    "make_call",
                    "calculator",
                    "definition",
                    "measurement_conversion",
                    "flip_coin",
                    "spelling",
                    "time",
                    "roll_dice",
                    "text",
                ],
            ),
            (
                "small_talk",
                "assistant_chat",
                &[
                    "who_made_you",
                    "meaning_of_life",
                    "who_do_you_work_for",
                    "do_you_have_pets",
                    "what_are_your_hobbies",
                    "fun_fact",
                    "what_is_your_name",
                    "where_are_you_from",
                    "goodbye",
                    "thank_you",
                    "greeting",
                    "tell_joke",
                    "are_you_a_bot",
                    "how_old_are_you",
                    "what_can_i_ask_you",
                ],
            ),
            (
                "meta",
                "assistant_chat",
                &[
                    "change_speed",
                    "user_name",
                    "whisper_mode",
                    "yes",
                    "change_volume",
                    "no",
                    "change_language",
                    "repeat",
                    "change_accent",
                    "cancel",
                    "sync_device",
                    "change_user_name",
                    "change_ai_name",
                    "reset_settings",
                    "maybe",
                ],
            ),
        ];
        build_tree("clinc150_official", domains)
    }

    /// Operational financial hierarchy grouping all 77 Banking77 intents into 6 functional domains.
    pub fn banking77_financial() -> Self {
        let domains: &[(&str, &str, &[&str])] = &[
            (
                "cards_and_security",
                "cards_cash",
                &[
                    "card_arrival",
                    "card_linking",
                    "card_delivery_estimate",
                    "card_not_working",
                    "lost_or_stolen_card",
                    "pin_blocked",
                    "contactless_not_working",
                    "getting_virtual_card",
                    "card_acceptance",
                    "getting_spare_card",
                    "order_physical_card",
                    "get_physical_card",
                    "visa_or_mastercard",
                    "virtual_card_not_working",
                    "get_disposable_virtual_card",
                    "disposable_card_limits",
                    "compromised_card",
                    "card_swallowed",
                    "change_pin",
                    "activate_my_card",
                    "card_about_to_expire",
                    "apple_pay_or_google_pay",
                ],
            ),
            (
                "card_payments_and_charges",
                "disputes_account",
                &[
                    "extra_charge_on_statement",
                    "card_payment_fee_charged",
                    "card_payment_not_recognised",
                    "direct_debit_payment_not_recognised",
                    "pending_card_payment",
                    "declined_card_payment",
                    "transaction_charged_twice",
                    "reverted_card_payment?",
                    "card_payment_wrong_exchange_rate",
                ],
            ),
            (
                "transfers_and_topups",
                "payments_transfers",
                &[
                    "automatic_top_up",
                    "top_up_by_bank_transfer_charge",
                    "pending_top_up",
                    "cancel_transfer",
                    "top_up_limits",
                    "transfer_not_received_by_recipient",
                    "top_up_reverted",
                    "topping_up_by_card",
                    "declined_transfer",
                    "pending_transfer",
                    "transfer_timing",
                    "beneficiary_not_allowed",
                    "transfer_fee_charged",
                    "receiving_money",
                    "failed_transfer",
                    "transfer_into_account",
                    "verify_top_up",
                    "top_up_by_cash_or_cheque",
                    "top_up_failed",
                    "top_up_by_card_charge",
                ],
            ),
            (
                "cash_atm_and_currency",
                "cards_cash",
                &[
                    "exchange_rate",
                    "pending_cash_withdrawal",
                    "fiat_currency_support",
                    "exchange_via_app",
                    "wrong_amount_of_cash_received",
                    "supported_cards_and_currencies",
                    "atm_support",
                    "declined_cash_withdrawal",
                    "wrong_exchange_rate_for_cash_withdrawal",
                    "cash_withdrawal_not_recognised",
                    "exchange_charge",
                    "cash_withdrawal_charge",
                    "country_support",
                ],
            ),
            (
                "refunds_and_balances",
                "disputes_account",
                &[
                    "balance_not_updated_after_cheque_or_cash_deposit",
                    "request_refund",
                    "Refund_not_showing_up",
                    "balance_not_updated_after_bank_transfer",
                ],
            ),
            (
                "account_and_identity",
                "disputes_account",
                &[
                    "age_limit",
                    "edit_personal_details",
                    "why_verify_identity",
                    "unable_to_verify_identity",
                    "passcode_forgotten",
                    "lost_or_stolen_phone",
                    "terminate_account",
                    "verify_source_of_funds",
                    "verify_my_identity",
                ],
            ),
        ];
        build_tree("banking77_financial", domains)
    }

    pub fn domain_of(&self, intent: &str) -> &str {
        self.intent_to_domain
            .get(intent)
            .map(String::as_str)
            .unwrap_or("unknown")
    }

    pub fn macro_of_domain(&self, dom: &str) -> &str {
        self.domain_to_macro
            .get(dom)
            .map(String::as_str)
            .unwrap_or("unknown")
    }
}

fn build_tree(name: &str, defs: &[(&str, &str, &[&str])]) -> TaxonomyHierarchy {
    let mut i2d = BTreeMap::new();
    let mut d2m = BTreeMap::new();
    for &(dom, mac, intents) in defs {
        d2m.insert(dom.to_string(), mac.to_string());
        for &intent in intents {
            i2d.insert(intent.to_string(), dom.to_string());
        }
    }
    TaxonomyHierarchy::from_pairs(name, i2d, d2m)
}

/// Five compared routing topologies (§8).
#[derive(Debug, Clone)]
pub struct HierarchicalSuiteModels {
    pub hierarchy: TaxonomyHierarchy,
    pub flat: SparseLinearClassifier,
    pub macro_router: SparseLinearClassifier,
    pub domain_router: SparseLinearClassifier,
    pub sub_domain_routers: BTreeMap<String, SparseLinearClassifier>,
    pub leaf_heads: BTreeMap<String, SparseLinearClassifier>,
    pub independent_domain_detectors: BTreeMap<String, SparseLinearClassifier>,
}

impl HierarchicalSuiteModels {
    pub fn fit(hierarchy: TaxonomyHierarchy, texts: &[&str], intents: &[&str], seed: u64) -> Self {
        let domains: Vec<String> = intents
            .iter()
            .map(|i| hierarchy.domain_of(i).to_string())
            .collect();
        let domain_refs: Vec<&str> = domains.iter().map(String::as_str).collect();
        let macros: Vec<String> = domains
            .iter()
            .map(|d| hierarchy.macro_of_domain(d).to_string())
            .collect();
        let macro_refs: Vec<&str> = macros.iter().map(String::as_str).collect();

        let cfg = LinearTrainConfig {
            c_reg: 4.0,
            epochs: 40,
            learning_rate: 0.12,
            batch_size: 128,
            seed,
        };
        let flat = SparseLinearClassifier::fit(
            texts,
            intents,
            SparseFeatureConfig::word_and_char_student(),
            &cfg,
        );
        let macro_router = SparseLinearClassifier::fit(
            texts,
            &macro_refs,
            SparseFeatureConfig::word_and_char_student(),
            &cfg,
        );
        let domain_router = SparseLinearClassifier::fit(
            texts,
            &domain_refs,
            SparseFeatureConfig::word_and_char_student(),
            &cfg,
        );

        let mut sub_domain_routers = BTreeMap::new();
        for (mac, mac_doms) in &hierarchy.macro_domains {
            let mac_set: BTreeSet<&str> = mac_doms.iter().map(String::as_str).collect();
            let mut m_texts = Vec::new();
            let mut m_doms = Vec::new();
            for ((&t, &d), _) in texts.iter().zip(domain_refs.iter()).zip(intents.iter()) {
                if mac_set.contains(d) {
                    m_texts.push(t);
                    m_doms.push(d);
                }
            }
            if !m_texts.is_empty() {
                sub_domain_routers.insert(
                    mac.clone(),
                    SparseLinearClassifier::fit(
                        &m_texts,
                        &m_doms,
                        SparseFeatureConfig::word_and_char_student(),
                        &cfg,
                    ),
                );
            }
        }

        let mut leaf_heads = BTreeMap::new();
        let mut independent_domain_detectors = BTreeMap::new();
        for dom in hierarchy.domain_intents.keys() {
            let mut d_texts = Vec::new();
            let mut d_intents = Vec::new();
            let mut bin_labels = Vec::new();
            for ((&t, &d), &intent) in texts.iter().zip(domain_refs.iter()).zip(intents.iter()) {
                if d == dom {
                    d_texts.push(t);
                    d_intents.push(intent);
                    bin_labels.push("IN_DOM");
                } else {
                    bin_labels.push("OUT_DOM");
                }
            }
            if !d_texts.is_empty() {
                leaf_heads.insert(
                    dom.clone(),
                    SparseLinearClassifier::fit(
                        &d_texts,
                        &d_intents,
                        SparseFeatureConfig::word_and_char_student(),
                        &cfg,
                    ),
                );
            }
            // Balance binary domain detector (max 2:1 OUT:IN) so independent detectors stay crisp.
            let in_indices: Vec<usize> = bin_labels
                .iter()
                .enumerate()
                .filter(|(_, &l)| l == "IN_DOM")
                .map(|(i, _)| i)
                .collect();
            let mut out_texts: Vec<&str> = Vec::new();
            let step = (texts.len() / (in_indices.len().max(1) * 2)).max(1);
            for (idx, &t) in texts.iter().enumerate().step_by(step) {
                if domain_refs[idx] != dom {
                    out_texts.push(t);
                }
            }
            let mut det_texts = Vec::with_capacity(d_texts.len() + out_texts.len());
            let mut det_labels = Vec::with_capacity(d_texts.len() + out_texts.len());
            for t in &d_texts {
                det_texts.push(*t);
                det_labels.push("IN_DOM");
            }
            for t in &out_texts {
                det_texts.push(*t);
                det_labels.push("OUT_DOM");
            }
            independent_domain_detectors.insert(
                dom.clone(),
                SparseLinearClassifier::fit(
                    &det_texts,
                    &det_labels,
                    SparseFeatureConfig::word_and_char_student(),
                    &LinearTrainConfig {
                        c_reg: 4.0,
                        epochs: 35,
                        learning_rate: 0.12,
                        batch_size: 64,
                        seed,
                    },
                ),
            );
        }

        Self {
            hierarchy,
            flat,
            macro_router,
            domain_router,
            sub_domain_routers,
            leaf_heads,
            independent_domain_detectors,
        }
    }

    pub fn predict_flat(&self, text: &str) -> (String, String, f64) {
        let p = self.flat.predict(text);
        let dom = self.hierarchy.domain_of(&p.label).to_string();
        (p.label, dom, p.confidence)
    }

    pub fn predict_domain_first(&self, text: &str) -> (String, String, f64) {
        let dp = self.domain_router.predict(text);
        let pred_dom = dp.label;
        if let Some(head) = self.leaf_heads.get(&pred_dom) {
            let lp = head.predict(text);
            (lp.label, pred_dom, dp.confidence * lp.confidence)
        } else {
            (String::new(), pred_dom, 0.0)
        }
    }

    /// Top-k soft Bayesian marginalization: P(y | x) = sum_{d in top_m} P(d | x) * P(y | d, x).
    pub fn predict_hierarchical_soft(&self, text: &str, top_m: usize) -> (String, String, f64) {
        let dp = self.domain_router.predict(text);
        let mut ranked_doms: Vec<(&String, &f64)> = dp.probabilities.iter().collect();
        ranked_doms.sort_by(|a, b| b.1.partial_cmp(a.1).unwrap_or(std::cmp::Ordering::Equal));
        let mut best_intent = String::new();
        let mut best_dom = ranked_doms.first().map(|x| x.0.clone()).unwrap_or_default();
        let mut best_prob = -1.0f64;
        for &(dom, &p_d) in ranked_doms.iter().take(top_m.max(1)) {
            if let Some(head) = self.leaf_heads.get(dom) {
                let lp = head.predict(text);
                for (intent, &p_y) in &lp.probabilities {
                    let joint = p_d * p_y;
                    if joint > best_prob {
                        best_prob = joint;
                        best_intent = intent.clone();
                        best_dom = dom.clone();
                    }
                }
            }
        }
        (best_intent, best_dom, best_prob.max(0.0))
    }

    /// 3-stage tree: Macro -> Sub-domain -> Leaf intent (top-2 branches per stage).
    pub fn predict_multistage(&self, text: &str) -> (String, String, f64) {
        let mp = self.macro_router.predict(text);
        let mut macs: Vec<(&String, &f64)> = mp.probabilities.iter().collect();
        macs.sort_by(|a, b| b.1.partial_cmp(a.1).unwrap_or(std::cmp::Ordering::Equal));

        let mut dom_post: BTreeMap<String, f64> = BTreeMap::new();
        for &(mac, &p_m) in macs.iter().take(2) {
            if let Some(sub) = self.sub_domain_routers.get(mac) {
                let sp = sub.predict(text);
                for (dom, &p_d_m) in &sp.probabilities {
                    *dom_post.entry(dom.clone()).or_default() += p_m * p_d_m;
                }
            }
        }
        let mut ranked_doms: Vec<(String, f64)> = dom_post.into_iter().collect();
        ranked_doms.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        let mut best_intent = String::new();
        let mut best_dom = ranked_doms.first().map(|x| x.0.clone()).unwrap_or_default();
        let mut best_prob = -1.0f64;
        for (dom, p_d) in ranked_doms.into_iter().take(2) {
            if let Some(head) = self.leaf_heads.get(&dom) {
                let lp = head.predict(text);
                for (intent, &p_y) in &lp.probabilities {
                    let joint = p_d * p_y;
                    if joint > best_prob {
                        best_prob = joint;
                        best_intent = intent.clone();
                        best_dom = dom.clone();
                    }
                }
            }
        }
        (best_intent, best_dom, best_prob.max(0.0))
    }

    /// Independent per-domain binary detectors paired with independent per-domain leaf heads.
    pub fn predict_independent_per_domain(&self, text: &str) -> (String, String, f64) {
        let mut best_intent = String::new();
        let mut best_dom = String::new();
        let mut best_score = -1.0f64;
        for (dom, det) in &self.independent_domain_detectors {
            let p_dom = det
                .predict(text)
                .probabilities
                .get("IN_DOM")
                .copied()
                .unwrap_or(0.0);
            if let Some(head) = self.leaf_heads.get(dom) {
                let lp = head.predict(text);
                let s = p_dom * lp.confidence;
                if s > best_score {
                    best_score = s;
                    best_intent = lp.label;
                    best_dom = dom.clone();
                }
            }
        }
        (best_intent, best_dom, best_score.max(0.0))
    }

    pub fn weight_bytes_breakdown(&self) -> BTreeMap<String, usize> {
        let flat = self.flat.weight_bytes();
        let dom = self.domain_router.weight_bytes();
        let mac = self.macro_router.weight_bytes()
            + self
                .sub_domain_routers
                .values()
                .map(|c| c.weight_bytes())
                .sum::<usize>();
        let leaves: usize = self.leaf_heads.values().map(|c| c.weight_bytes()).sum();
        let indep: usize = self
            .independent_domain_detectors
            .values()
            .map(|c| c.weight_bytes())
            .sum();
        let mut map = BTreeMap::new();
        map.insert("flat".to_string(), flat);
        map.insert("domain_first".to_string(), dom + leaves);
        map.insert("hierarchical_bayes".to_string(), dom + leaves);
        map.insert("multistage".to_string(), mac + leaves);
        map.insert("independent_per_domain".to_string(), indep + leaves);
        map
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HierarchyArchEval {
    pub architecture: String,
    pub id_accuracy: f64,
    pub macro_f1: f64,
    pub domain_accuracy: f64,
    pub domain_error_rate: f64,
    pub error_propagation_frac: f64,
    pub unknown_domain_auroc: Option<f64>,
    pub oos_auroc: Option<f64>,
    pub weight_ram_bytes: usize,
    pub p50_us: u128,
    pub p95_us: u128,
}

pub fn evaluate_hierarchy_arch<F>(
    arch: &str,
    hierarchy: &TaxonomyHierarchy,
    weight_ram_bytes: usize,
    val_id: &[(&str, &str)],
    val_unk_dom: &[&str],
    val_oos: &[&str],
    predict_fn: F,
) -> HierarchyArchEval
where
    F: Fn(&str) -> (String, String, f64),
{
    for (t, _) in val_id.iter().take(16) {
        let _ = predict_fn(t);
    }
    let mut cm = ConfusionMatrix::default();
    let mut id_ok = 0usize;
    let mut dom_ok = 0usize;
    let mut wrong_due_to_domain = 0usize;
    let mut total_errors = 0usize;
    let mut lats = Vec::with_capacity(val_id.len());
    let mut id_scores = Vec::with_capacity(val_id.len());

    for &(text, truth_intent) in val_id {
        let truth_dom = hierarchy.domain_of(truth_intent);
        let t0 = Instant::now();
        let (pred_intent, pred_dom, score) = predict_fn(text);
        lats.push(t0.elapsed().as_micros());
        id_scores.push((score, true));

        cm.add(truth_intent, &pred_intent);
        let leaf_ok = pred_intent == truth_intent;
        let d_ok = pred_dom == truth_dom;
        if d_ok {
            dom_ok += 1;
        }
        if leaf_ok {
            id_ok += 1;
        } else {
            total_errors += 1;
            if !d_ok {
                wrong_due_to_domain += 1;
            }
        }
    }
    lats.sort_unstable();
    let p50_us = lats.get(lats.len() / 2).copied().unwrap_or(0);
    let p95_us = lats.get((lats.len() * 95) / 100).copied().unwrap_or(0);

    let unknown_domain_auroc = if val_unk_dom.is_empty() {
        None
    } else {
        let mut pairs = id_scores.clone();
        for &t in val_unk_dom {
            let (_, _, s) = predict_fn(t);
            pairs.push((s, false));
        }
        Some(evaluate_ood_separation(&pairs).auroc)
    };
    let oos_auroc = if val_oos.is_empty() {
        None
    } else {
        let mut pairs = id_scores;
        for &t in val_oos {
            let (_, _, s) = predict_fn(t);
            pairs.push((s, false));
        }
        Some(evaluate_ood_separation(&pairs).auroc)
    };

    let n = val_id.len().max(1);
    HierarchyArchEval {
        architecture: arch.to_string(),
        id_accuracy: id_ok as f64 / n as f64,
        macro_f1: cm.macro_f1().unwrap_or(0.0),
        domain_accuracy: dom_ok as f64 / n as f64,
        domain_error_rate: 1.0 - (dom_ok as f64 / n as f64),
        error_propagation_frac: wrong_due_to_domain as f64 / total_errors.max(1) as f64,
        unknown_domain_auroc,
        oos_auroc,
        weight_ram_bytes,
        p50_us,
        p95_us,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banking77_and_clinc150_hierarchies_are_complete_and_disjoint() {
        let clinc = TaxonomyHierarchy::clinc150_official();
        assert_eq!(clinc.intent_to_domain.len(), 150);
        assert_eq!(clinc.domain_intents.len(), 10);

        let b77 = TaxonomyHierarchy::banking77_financial();
        assert_eq!(b77.intent_to_domain.len(), 77);
        assert_eq!(b77.domain_intents.len(), 6);
    }
}
