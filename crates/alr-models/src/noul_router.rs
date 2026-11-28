//! V5 Noul task-type routing, hypothesis formulations, and binary domain classification (§13).
//!
//! Decomposes Noul ("Yes / No / Unsure") verification into explicit task classes so
//! numeric, temporal, attribute, and policy predicates never depend blindly on
//! generic sentence-pair NLI models, while semantic entailment tasks can evaluate
//! structured hypothesis formulations or trained binary domain classifiers.

use crate::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Structural category of a Noul predicate / proposition check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoulTaskType {
    /// Quantitative comparison: amounts, counts, percentages, limits, ranges.
    NumericPredicate,
    /// Deadlines, business days, hours, expiration windows, chronological checks.
    TemporalCondition,
    /// Authorization, MFA/2FA, compliance, access boundaries, approval requirements.
    AuthorizationRisk,
    /// Presence/absence/validity of required IDs, documents, receipts, attachments.
    AttributePresence,
    /// Company policy, SLA, refund/cancellation/warranty rules.
    GeneralPolicy,
    /// General natural-language premise-hypothesis entailment.
    TextualEntailment,
    /// Explicit domain binary classification task (trained on labeled binary pairs).
    DomainBinaryIntent,
}

impl NoulTaskType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NumericPredicate => "numeric_predicate",
            Self::TemporalCondition => "temporal_condition",
            Self::AuthorizationRisk => "authorization_risk",
            Self::AttributePresence => "attribute_presence",
            Self::GeneralPolicy => "general_policy",
            Self::TextualEntailment => "textual_entailment",
            Self::DomainBinaryIntent => "domain_binary_intent",
        }
    }
}

/// Hypothesis formulation strategy for premise-hypothesis / Noul checks (§13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoulHypothesisFormulation {
    RawProposition,
    DeclarativeStatement,
    SubjectPredicateObject,
    PositiveNegativePair,
    MultiClause,
}

/// Rendered hypotheses for an input check.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormulatedHypotheses {
    pub positive_clauses: Vec<String>,
    pub negative_hypothesis: Option<String>,
}

/// Recommended routing target selected before model execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoulRouteRecommendation {
    pub task_type: NoulTaskType,
    pub recommended_engine: &'static str,
    pub allow_probabilistic_override: bool,
    pub reason: String,
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

/// Classify a Noul check into its dominant structural task type.
pub fn classify_noul_task(
    proposition: Option<&str>,
    criteria: Option<&str>,
    context_text: &str,
) -> NoulTaskType {
    let query = format!(
        "{} {} {}",
        proposition.unwrap_or_default(),
        criteria.unwrap_or_default(),
        context_text
    )
    .to_ascii_lowercase();
    let prop_only = format!(
        "{} {}",
        proposition.unwrap_or_default(),
        criteria.unwrap_or_default()
    )
    .to_ascii_lowercase();

    // Authorization and privilege constraints must be caught before semantic paths.
    if contains_any(
        &prop_only,
        &[
            "autoriz",
            "approv",
            "aprovac",
            "aprovaç",
            "2fa",
            "mfa",
            "token",
            "permiss",
            "admin",
            "lgpd",
            "gdpr",
            "pci",
            "fraud",
            "fraude",
            "bloque",
            "irrevers",
            "compliant",
            "compliance",
        ],
    ) {
        return NoulTaskType::AuthorizationRisk;
    }

    // Temporal conditions: deadlines, business days, hours, windows.
    if contains_any(
        &prop_only,
        &[
            "dias", "dia ", "horas", "hora", "prazo", "venc", "expir", "antes", "depois", "days",
            "hours", "within", "deadline", "until", "before", "after", "uteis", "úteis", "meses",
            "anos",
        ],
    ) {
        return NoulTaskType::TemporalCondition;
    }

    // Numeric predicates: currencies, percentages, min/max quantities.
    let has_digit = prop_only.chars().any(|c| c.is_ascii_digit());
    if has_digit
        || contains_any(
            &prop_only,
            &[
                "r$",
                "$",
                "%",
                "valor",
                "limite",
                "minimo",
                "mínimo",
                "maximo",
                "máximo",
                "acima",
                "abaixo",
                "pelo menos",
                "menor que",
                "maior que",
                "amount",
                "minimum",
                "maximum",
                "exceed",
                "threshold",
                "quantia",
            ],
        )
    {
        return NoulTaskType::NumericPredicate;
    }

    // Required document / field presence checks.
    if contains_any(
        &prop_only,
        &[
            "cpf",
            "cnpj",
            "documento",
            "comprovante",
            "anexo",
            "assinad",
            "preenchid",
            "presente",
            "informad",
            "nota fiscal",
            "fatura",
            "attached",
            "missing",
            "verified",
            "validado",
            "identidade",
        ],
    ) {
        return NoulTaskType::AttributePresence;
    }

    // Domain policy rules vs pure textual entailment.
    if contains_any(
        &query,
        &[
            "politica",
            "política",
            "reembolso",
            "cancelamento",
            "garantia",
            "troca",
            "chargeback",
            "estorno",
            "elegivel",
            "elegível",
            "regra",
            "policy",
            "refund",
            "eligible",
            "sla",
            "tier",
            "contrato",
        ],
    ) {
        return NoulTaskType::GeneralPolicy;
    }

    NoulTaskType::TextualEntailment
}

/// Produce a safe routing recommendation from task classification.
pub fn route_noul_task(
    proposition: Option<&str>,
    criteria: Option<&str>,
    context_text: &str,
    has_trained_binary: bool,
) -> NoulRouteRecommendation {
    let task_type = classify_noul_task(proposition, criteria, context_text);
    match task_type {
        NoulTaskType::NumericPredicate => NoulRouteRecommendation {
            task_type,
            recommended_engine: "deterministic_numeric",
            allow_probabilistic_override: false,
            reason: "numeric comparison requires exact rule/threshold check, never generic NLI".into(),
        },
        NoulTaskType::TemporalCondition => NoulRouteRecommendation {
            task_type,
            recommended_engine: "deterministic_temporal",
            allow_probabilistic_override: false,
            reason: "temporal deadline/window must use parsed duration/date bounds".into(),
        },
        NoulTaskType::AuthorizationRisk => NoulRouteRecommendation {
            task_type,
            recommended_engine: "deterministic_policy",
            allow_probabilistic_override: false,
            reason: "authorization/compliance gates must remain deterministic".into(),
        },
        NoulTaskType::AttributePresence => NoulRouteRecommendation {
            task_type,
            recommended_engine: "deterministic_attribute",
            allow_probabilistic_override: false,
            reason: "field/document presence checks inspect structured fields first".into(),
        },
        NoulTaskType::GeneralPolicy | NoulTaskType::DomainBinaryIntent => NoulRouteRecommendation {
            task_type,
            recommended_engine: if has_trained_binary {
                "trained_binary_domain"
            } else {
                "deterministic_or_abstain"
            },
            allow_probabilistic_override: false,
            reason: "business policy predicates require trained domain examples or deterministic policy; abstain if uncertain".into(),
        },
        NoulTaskType::TextualEntailment => NoulRouteRecommendation {
            task_type,
            recommended_engine: if has_trained_binary {
                "trained_binary_plus_nli"
            } else {
                "nli_entailment"
            },
            allow_probabilistic_override: false,
            reason: "open textual entailment can consult NLI entailment + binary domain evidence".into(),
        },
    }
}

/// Strip leading/trailing question markers to build a cleaner affirmative statement.
fn normalize_declarative(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches(['?', '.', '!']).trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    for prefix in [
        "o texto afirma que ",
        "a mensagem confirma que ",
        "confirma-se que ",
        "é verdade que ",
        "e verdade que ",
        "does the message confirm that ",
        "is it true that ",
    ] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let offset = trimmed.len().saturating_sub(rest.len());
            let clean = trimmed[offset..].trim();
            if !clean.is_empty() {
                return clean.to_string();
            }
        }
    }
    trimmed.to_string()
}

/// Format Noul premise/proposition/criteria using one of the 5 structured formulations.
pub fn formulate_hypotheses(
    proposition: &str,
    criteria: Option<&str>,
    formulation: NoulHypothesisFormulation,
) -> FormulatedHypotheses {
    let clean_prop = proposition.trim();
    let decl = normalize_declarative(clean_prop);
    let crit = criteria.map(str::trim).filter(|s| !s.is_empty());

    match formulation {
        NoulHypothesisFormulation::RawProposition => FormulatedHypotheses {
            positive_clauses: vec![clean_prop.to_string()],
            negative_hypothesis: None,
        },
        NoulHypothesisFormulation::DeclarativeStatement => {
            let h = match crit {
                Some(c) if !decl.is_empty() => format!("{decl}. {c}."),
                Some(c) => format!("{c}."),
                None if !decl.is_empty() => format!("{decl}."),
                None => clean_prop.to_string(),
            };
            FormulatedHypotheses {
                positive_clauses: vec![h],
                negative_hypothesis: None,
            }
        }
        NoulHypothesisFormulation::SubjectPredicateObject => {
            let h = match crit {
                Some(c) => {
                    format!("O contexto satisfaz a condição: {decl}. Critério atendido: {c}.")
                }
                None => format!("O contexto satisfaz a condição: {decl}."),
            };
            FormulatedHypotheses {
                positive_clauses: vec![h],
                negative_hypothesis: None,
            }
        }
        NoulHypothesisFormulation::PositiveNegativePair => {
            let pos = match crit {
                Some(c) => format!("Sim, está confirmado que {decl} ({c})."),
                None => format!("Sim, está confirmado que {decl}."),
            };
            let neg = match crit {
                Some(c) => format!("Não, {decl} não é atendido ou viola {c}."),
                None => format!("Não, {decl} não é verdade ou não foi atendido."),
            };
            FormulatedHypotheses {
                positive_clauses: vec![pos],
                negative_hypothesis: Some(neg),
            }
        }
        NoulHypothesisFormulation::MultiClause => {
            let mut clauses = Vec::new();
            for part in decl.split([';', '|']) {
                let p = part.trim();
                if !p.is_empty() {
                    clauses.push(p.to_string());
                }
            }
            if let Some(c) = crit {
                for part in c.split([';', '|']) {
                    let p = part.trim();
                    if !p.is_empty() {
                        clauses.push(p.to_string());
                    }
                }
            }
            if clauses.is_empty() {
                clauses.push(clean_prop.to_string());
            }
            FormulatedHypotheses {
                positive_clauses: clauses,
                negative_hypothesis: None,
            }
        }
    }
}

/// Domain-trained binary classifier for Noul / textual entailment pairs (`YES` / `NO`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoulBinaryDomainClassifier {
    pub positive_label: String,
    pub negative_label: String,
    pub positive_threshold: f64,
    pub classifier: SparseLinearClassifier,
}

/// Formatted input pair combining state/premise and proposition/hypothesis with lexical overlap features.
pub fn format_noul_pair_text(premise: &str, hypothesis: &str, criteria: Option<&str>) -> String {
    let p_norm = premise.trim();
    let h_norm = hypothesis.trim();
    let crit_norm = criteria.unwrap_or("").trim();
    let p_tokens: std::collections::BTreeSet<String> = p_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 3)
        .map(|t| t.to_ascii_lowercase())
        .collect();
    let h_tokens: std::collections::BTreeSet<String> = h_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 3)
        .map(|t| t.to_ascii_lowercase())
        .collect();
    let overlap = p_tokens.intersection(&h_tokens).count();
    let ratio_bucket = if h_tokens.is_empty() {
        0
    } else {
        (overlap * 4) / h_tokens.len()
    };
    let h_prefixed: String = h_tokens
        .iter()
        .map(|t| format!("hyp_{t}"))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "premise: {p_norm} | hypothesis: {h_norm} | criteria: {crit_norm} | overlap_bucket_{ratio_bucket} | {h_prefixed}"
    )
}

impl NoulBinaryDomainClassifier {
    pub fn fit(
        pairs: &[(&str, &str, Option<&str>, bool)],
        positive_threshold: f64,
        seed: u64,
    ) -> Self {
        let formatted: Vec<String> = pairs
            .iter()
            .map(|(p, h, c, _)| format_noul_pair_text(p, h, *c))
            .collect();
        let text_refs: Vec<&str> = formatted.iter().map(String::as_str).collect();
        let label_refs: Vec<&str> = pairs
            .iter()
            .map(|(_, _, _, y)| if *y { "YES" } else { "NO" })
            .collect();
        let classifier = SparseLinearClassifier::fit(
            &text_refs,
            &label_refs,
            SparseFeatureConfig::hybrid_sparse_masked(),
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 40,
                learning_rate: 0.10,
                batch_size: 64,
                seed,
            },
        );
        Self {
            positive_label: "YES".to_string(),
            negative_label: "NO".to_string(),
            positive_threshold,
            classifier,
        }
    }

    pub fn predict_proba(
        &self,
        premise: &str,
        hypothesis: &str,
        criteria: Option<&str>,
    ) -> (f64, BTreeMap<String, f64>) {
        let text = format_noul_pair_text(premise, hypothesis, criteria);
        let pred = self.classifier.predict(&text);
        let p_yes = pred
            .probabilities
            .get(&self.positive_label)
            .copied()
            .unwrap_or(0.0);
        (p_yes, pred.probabilities)
    }

    /// Predict YES, NO, or abstain (`None`) when probability lies within the uncertainty band.
    pub fn predict_with_abstain(
        &self,
        premise: &str,
        hypothesis: &str,
        criteria: Option<&str>,
        abstain_band: f64,
    ) -> (Option<bool>, f64) {
        let (p_yes, _) = self.predict_proba(premise, hypothesis, criteria);
        let dist = (p_yes - self.positive_threshold).abs();
        if dist < abstain_band {
            (None, p_yes)
        } else {
            (Some(p_yes >= self.positive_threshold), p_yes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_router_identifies_numeric_temporal_auth_and_entailment() {
        assert_eq!(
            classify_noul_task(Some("O valor ultrapassa R$ 500,00?"), None, "{}"),
            NoulTaskType::NumericPredicate
        );
        assert_eq!(
            classify_noul_task(Some("Foi solicitado em menos de 7 dias úteis?"), None, "{}"),
            NoulTaskType::TemporalCondition
        );
        assert_eq!(
            classify_noul_task(Some("O gestor aprovou com 2FA?"), None, "{}"),
            NoulTaskType::AuthorizationRisk
        );
        assert_eq!(
            classify_noul_task(Some("O CPF do cliente foi anexado no pedido?"), None, "{}"),
            NoulTaskType::AttributePresence
        );
        assert_eq!(
            classify_noul_task(
                Some("Um cachorro está correndo na grama"),
                None,
                "Um cão corre no parque"
            ),
            NoulTaskType::TextualEntailment
        );
    }

    #[test]
    fn formulations_build_expected_positive_and_negative_hypotheses() {
        let f = formulate_hypotheses(
            "O texto afirma que o cliente recebeu o produto?",
            Some("Entrega confirmada"),
            NoulHypothesisFormulation::PositiveNegativePair,
        );
        assert_eq!(f.positive_clauses.len(), 1);
        assert!(f.positive_clauses[0].contains("o cliente recebeu o produto"));
        assert!(f.negative_hypothesis.as_ref().unwrap().contains("Não,"));
    }
}
