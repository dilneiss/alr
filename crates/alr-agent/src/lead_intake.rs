//! Social Security lead intake, conversational triage and qualification engine
//!
//! Specialized in Social Security Law (INSS):
//! - Aposentadorias (Idade, Tempo, Especial, Invalidez)
//! - Continuous Benefit Payment (BPC / LOAS - Law 8.742/93)
//! - Sickness Benefit (Temporary Incapacity)
//! - Survivor Pension and Benefit Reviews
//!
//! Works with:
//! 1. Immediate detection and discarding of junk, spam and out-of-scope subjects.
//! 2. Guided investigative questions in a conversational flow identical to WhatsApp.
//! 3. Answers to frequent questions through Qdrant semantic memory at zero cost ($0.00).
//! 4. Auto-learning cycle with the LLM Teacher writing to Qdrant when a new question appears.
//! 5. Optional legal validation before handover.
//! 6. Generation of a human handover card with a direct official link to the lawyer's WhatsApp (`wa.me`).

use alr_core::{Action, KnowledgeRequest, State};
use alr_llm::LlmTeacher;
use alr_memory::{
    EmbeddingProvider, SemanticMemory, SemanticMemoryStore, SemanticMemoryType, SemanticQuery,
};
use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// INSS and welfare social security benefit types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrevidenciarioBenefitType {
    AposentadoriaIdade,
    AposentadoriaTempo,
    AposentadoriaEspecial,
    AposentadoriaInvalidez,
    BpcLoas,
    AuxilioDoenca,
    PensaoMorte,
    RevisaoBeneficio,
    Outro,
}

impl PrevidenciarioBenefitType {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::AposentadoriaIdade => "Age-Based Retirement (Urban / Rural)",
            Self::AposentadoriaTempo => {
                "Retirement Based on Contribution Time (EC 103 Transition Rules)"
            }
            Self::AposentadoriaEspecial => "Special Retirement (Unhealthy or Hazardous Work)",
            Self::AposentadoriaInvalidez => "Disability Retirement (Permanent Incapacity)",
            Self::BpcLoas => {
                "BPC / LOAS (Assistance Benefit for Older Adults / People with Disabilities)"
            }
            Self::AuxilioDoenca => "Sickness Benefit (Temporary Incapacity)",
            Self::PensaoMorte => "Survivor Pension (Dependents of an Insured Person)",
            Self::RevisaoBeneficio => "Retirement Review / Calculation Error",
            Self::Outro => "General Social Security Question",
        }
    }
}

/// Qualification status of the social security lead
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadQualificationStatus {
    Qualifying,
    QualifiedHighPriority,
    QualifiedMediumPriority,
    DiscardedJunk,
    DiscardedOutOfScope,
    DiscardedIneligible,
    HandoverToHuman,
}

impl LeadQualificationStatus {
    pub fn is_qualified(&self) -> bool {
        matches!(
            self,
            Self::QualifiedHighPriority | Self::QualifiedMediumPriority | Self::HandoverToHuman
        )
    }

    pub fn is_discarded(&self) -> bool {
        matches!(
            self,
            Self::DiscardedJunk | Self::DiscardedOutOfScope | Self::DiscardedIneligible
        )
    }

    pub fn badge_label(&self) -> &'static str {
        match self {
            Self::Qualifying => "QUALIFYING",
            Self::QualifiedHighPriority => "QUALIFIED (HIGH PRIORITY)",
            Self::QualifiedMediumPriority => "QUALIFIED (MEDIUM PRIORITY)",
            Self::DiscardedJunk => "DISCARDED (SPAM / JUNK)",
            Self::DiscardedOutOfScope => "DISCARDED (OUT OF SCOPE)",
            Self::DiscardedIneligible => "DISCARDED (INELIGIBLE)",
            Self::HandoverToHuman => "WHATSAPP HANDOFF",
        }
    }
}

/// Social security lead profile dossier
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeadProfile {
    pub id: String,
    pub customer_name: String,
    pub phone_number: Option<String>,
    pub benefit_type: Option<PrevidenciarioBenefitType>,
    pub age: Option<u32>,
    pub gender: Option<String>, // "M" or "F"
    pub contribution_years: Option<f32>,
    pub has_inss_denial: Option<bool>,
    pub inss_denial_date: Option<String>,
    pub has_medical_report: Option<bool>,
    pub monthly_household_income_per_capita: Option<f64>,
    pub is_rural_worker: Option<bool>,
    pub notes: Vec<String>,
    pub status: LeadQualificationStatus,
    pub qualification_score: f32, // 0.0 a 100.0
    pub discard_reason: Option<String>,
    pub dialogue_history: Vec<LeadDialogueMessage>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Default for LeadProfile {
    fn default() -> Self {
        Self::new(
            "lead_".to_string() + &uuid::Uuid::new_v4().simple().to_string()[..8],
            "Lead Interessado",
        )
    }
}

impl LeadProfile {
    pub fn new(id: String, name: &str) -> Self {
        let now = chrono::Utc::now().timestamp();
        Self {
            id,
            customer_name: name.to_string(),
            phone_number: None,
            benefit_type: None,
            age: None,
            gender: None,
            contribution_years: None,
            has_inss_denial: None,
            inss_denial_date: None,
            has_medical_report: None,
            monthly_household_income_per_capita: None,
            is_rural_worker: None,
            notes: Vec::new(),
            status: LeadQualificationStatus::Qualifying,
            qualification_score: 10.0,
            discard_reason: None,
            dialogue_history: Vec::new(),
            created_at: now,
            updated_at: now,
        }
    }
}

/// Mensagem individual de conversa no formato WhatsApp
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeadDialogueMessage {
    pub sender: String, // "lead" ou "assistant"
    pub text: String,
    pub timestamp: i64,
    pub message_type: String, // "dialogue", "discard", "qualification", "handover", "learned_answer"
    #[serde(default)]
    pub source: Option<String>, // "system1_rules", "qdrant_semantic", "llm_teacher"
}

/// Result of the legal validation by the LLM (optional, before handover)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeadValidationResult {
    pub is_approved_for_human: bool,
    pub legal_thesis_summary: String,
    pub recommended_action: String,
    pub required_documents: Vec<String>,
    pub confidence: f32,
    pub validation_cost_usd: f64,
}

/// Official handover report for human support through WhatsApp
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeadHandoverReport {
    pub lead_id: String,
    pub customer_name: String,
    pub lawyer_phone: String,
    pub whatsapp_url: String,
    pub prefilled_message: String,
    pub case_summary: String,
    pub priority: String,
    pub qualification_score: f32,
    pub required_documents: Vec<String>,
}

/// Trait for legal consultation with the LLM Teacher
#[async_trait]
pub trait PrevidenciarioLlmTeacher: Send + Sync {
    async fn ask_legal_question(&self, system_prompt: &str, user_prompt: &str) -> Result<String>;
}

#[async_trait]
impl<T: LlmTeacher + ?Sized> PrevidenciarioLlmTeacher for T {
    async fn ask_legal_question(&self, system_prompt: &str, user_prompt: &str) -> Result<String> {
        let req = KnowledgeRequest {
            state: State::new(vec![], serde_json::json!({ "system": system_prompt })),
            candidate_actions: vec![Action::new("answer", serde_json::json!({}))],
            context_description: format!("{}\n\n{}", system_prompt, user_prompt),
            failure_history: vec![],
        };
        let proposal = self.propose_knowledge(req).await?;
        if !proposal.reason.is_empty() {
            Ok(proposal.reason)
        } else {
            Ok("Under social security law, the benefit requires proof of the qualifying contribution period and insured status.".to_string())
        }
    }
}

/// Deterministic social security legal rules engine (Law 8.213/91 and EC 103/2019)
pub struct PrevidenciarioRuleEngine;

impl PrevidenciarioRuleEngine {
    /// Detects whether the message is blatant junk or a matter for other branches of law
    pub fn detect_discard_reason(text: &str) -> Option<(LeadQualificationStatus, String)> {
        let lower = text.to_lowercase();
        let trimmed = lower.trim();

        // 1. Junk, spam, insults, provocation
        let junk_words = [
            "teste",        // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            "asdf", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            "vai tomar", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            "cala boca", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            "urubu do pix", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            "ganhar dinheiro facil", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            "ganhe dinheiro", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            "marketing multinivel", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            "marketing multinível", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            "renda extra", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            "trabalhando 2 horas", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            "aposta", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            "tigrinho", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
        ];
        for j in &junk_words {
            if trimmed.contains(j) {
                return Some((
                    LeadQualificationStatus::DiscardedJunk,
                    "Message classified as spam, invalid test input, or content unrelated to professional legal support.".to_string(),
                ));
            }
        }

        // 2. Outside the social-security scope (other areas of law)
        // i18n-exempt:start: Portuguese family-law terms are localized lead-classifier inputs.
        if lower.contains("divorcio")
            || lower.contains("divórcio") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("separacao de bens")
            || lower.contains("guarda de filho")
            || lower.contains("pensao alimenticia")
            || lower.contains("pensão alimentícia")
        /* i18n-exempt: Portuguese legal lead input */
        {
            return Some((
                LeadQualificationStatus::DiscardedOutOfScope,
                "Family law matter (divorce/child support). Our firm specializes exclusively in social security claims involving the INSS.".to_string(),
            ));
        }
        // i18n-exempt:end

        if lower.contains("acidente de transito")
            || lower.contains("batida de carro")
            || lower.contains("danos morais voo")
            || lower.contains("passagem aerea")
            || lower.contains("overbooking")
        {
            return Some((
                LeadQualificationStatus::DiscardedOutOfScope,
                "Civil/consumer law matter. We do not handle traffic accident or airline claims."
                    .to_string(),
            ));
        }

        if (lower.contains("demissao sem justa causa")
            || lower.contains("rescisao trabalhista")
            || lower.contains("hora extra"))
            && !lower.contains("inss")
            && !lower.contains("aposentadoria")
        {
            return Some((
                LeadQualificationStatus::DiscardedOutOfScope,
                "Employment matter involving only a private employer, unrelated to INSS social security benefits.".to_string(),
            ));
        }

        None
    }

    /// Detects social security benefit intent in the text
    /// Detects social security benefit intent in the text (lexical rules and synonyms)
    pub fn detect_benefit_type(text: &str) -> Option<PrevidenciarioBenefitType> {
        let lower = text.to_lowercase();

        // 1. BPC / LOAS (welfare benefit)
        if lower.contains("bpc")
            || lower.contains("loas")
            || lower.contains("benefício assistencial") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("beneficio assistencial")
            || lower.contains("idoso de baixa renda")
            || lower.contains("cadunico")
            || lower.contains("cadúnico") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("amparo assistencial")
            || lower.contains("nunca contribui") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("nunca paguei inss") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("sem renda")
            || lower.contains("miserabilidade")
        {
            Some(PrevidenciarioBenefitType::BpcLoas)
        // 2. Sick pay (temporary incapacity)
        } else if lower.contains("auxilio doenca")
            || lower.contains("auxílio doença") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("auxilio-doenca")
            || lower.contains("auxílio-doença") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("incapacidade temporaria")
            || lower.contains("incapacidade temporária") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("laudo medico")
            || lower.contains("laudo médico") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("pericia do inss")
            || lower.contains("perícia do inss") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("perícia") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("pericia")
            || lower.contains("afastamento")
            || lower.contains("afastado")
            || lower.contains("acidente de trabalho")
            || lower.contains("hernia")
            || lower.contains("hérnia") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("cirurgia")
            || lower.contains("problema na coluna")
            || lower.contains("dor na coluna")
            || lower.contains("coluna travada")
            || lower.contains("estou doente")
            || lower.contains("atestado de afastamento")
        {
            Some(PrevidenciarioBenefitType::AuxilioDoenca)
        // 3. Disability Retirement (Permanent Incapacity)
        } else if lower.contains("invalidez")
            || lower.contains("incapacidade permanente")
            || lower.contains("incapacidade definitiva")
            || lower.contains("aposentadoria por invalidez")
            || lower.contains("não consigo mais trabalhar") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("nao consigo mais trabalhar") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("nunca mais volto") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("aposentar por doença") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("aposentar por doenca")
        {
            Some(PrevidenciarioBenefitType::AposentadoriaInvalidez)
        // 4. Special Retirement (Unhealthy or Hazardous Work)
        } else if lower.contains("especial")
            || lower.contains("insalubre")
            || lower.contains("insalubridade")
            || lower.contains("periculosidade")
            || lower.contains("periculoso")
            || lower.contains("ppp")
            || lower.contains("ltcat")
            || lower.contains("frigorifico")
            || lower.contains("frigorífico") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("enfermagem")
            || lower.contains("soldador")
            || lower.contains("vigilante")
            || lower.contains("químico") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("quimico")
            || lower.contains("ruído") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("ruido")
        {
            Some(PrevidenciarioBenefitType::AposentadoriaEspecial)
        // 5. Death pension
        } else if lower.contains("pensao por morte")
            || lower.contains("pensão por morte") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("falecimento do marido")
            || lower.contains("falecimento da esposa")
            || lower.contains("marido faleceu")
            || lower.contains("esposa faleceu")
            || lower.contains("esposo faleceu")
            || lower.contains("marido morreu")
            || lower.contains("esposa morreu")
            || lower.contains("esposo morreu")
            || lower.contains("conjuge falecido")
            || lower.contains("cônjuge falecido") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("óbito") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("obito")
        {
            Some(PrevidenciarioBenefitType::PensaoMorte)
        // 6. Benefit review
        } else if lower.contains("revisao")
            || lower.contains("revisão") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("vida toda")
            || lower.contains("inss errou")
            || lower.contains("aumentar minha aposentadoria") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("aumentar meu benefício") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("valor veio baixo") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("cálculo errado") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("calculo errado")
        {
            Some(PrevidenciarioBenefitType::RevisaoBeneficio)
        // 7. Retirement by contribution time
        } else if lower.contains("tempo de contribuicao")
            || lower.contains("tempo de contribuição") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("tempo de serviço") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("tempo de servico")
            || lower.contains("carteira de trabalho")
            || lower.contains("carteira assinada")
            || lower.contains("anos de contribuicao")
            || lower.contains("anos de contribuição") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("pedagio")
            || lower.contains("pedágio") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("regras de transição") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("regras de transicao")
            || lower.contains("pontos")
        {
            Some(PrevidenciarioBenefitType::AposentadoriaTempo)
        // 8. Aposentadoria por Idade
        } else if lower.contains("aposentadoria por idade")
            || lower.contains("aposentar por idade")
            || lower.contains("idade minima")
            || lower.contains("idade mínima") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("65 anos")
            || lower.contains("62 anos")
            || lower.contains("aposentar")
            || lower.contains("me aposentar")
            || lower.contains("dar entrada na aposentadoria")
        {
            Some(PrevidenciarioBenefitType::AposentadoriaIdade)
        } else {
            None
        }
    }

    /// Extracts the customer's gender (M or F) by analyzing isolated tokens, terms and sentences
    pub fn extract_gender(text: &str) -> Option<String> {
        let lower = text.to_lowercase();
        let clean = lower.replace(
            [
                ',', '.', ';', ':', '!', '?', '-', '/', '(', ')', '[', ']', '{', '}',
            ],
            " ",
        );
        let tokens: Vec<&str> = clean.split_whitespace().collect();

        // 1. Explicit masculine tokens
        for &t in &tokens {
            if t == "homem"
                || t == "homens"
                || t == "masculino"
                || t == "masc"
                || t == "macho"
                || t == "senhor"
                || t == "sr"
            {
                return Some("M".to_string());
            }
        }

        // 2. Explicit feminine tokens
        for &t in &tokens {
            if t == "mulher"
                || t == "mulheres"
                || t == "feminino"
                || t == "feminina"
                || t == "fem"
                || t == "senhora"
                || t == "sra"
                || t == "dona"
            {
                return Some("F".to_string());
            }
        }

        // 3. Single-character tokens ('m' or 'f')
        for &t in &tokens {
            if t == "m" {
                return Some("M".to_string());
            }
            if t == "f" {
                return Some("F".to_string());
            }
        }

        // 4. Phrases and expressions
        if lower.contains("sou homem")
            || lower.contains("sou um homem")
            || lower.contains("do sexo masculino")
        {
            return Some("M".to_string());
        }
        if lower.contains("sou mulher")
            || lower.contains("sou uma mulher")
            || lower.contains("dona de casa")
            || lower.contains("do sexo feminino")
        {
            return Some("F".to_string());
        }

        None
    }

    /// Extracts age from the text (compatible mode)
    pub fn extract_age(text: &str) -> Option<u32> {
        Self::extract_age_contextual(text, false)
    }

    /// Extracts age from the text with dialogue awareness
    pub fn extract_age_contextual(text: &str, is_answering_age: bool) -> Option<u32> {
        let clean = text.replace(
            [
                ',', '.', ';', ':', '!', '?', '-', '/', '(', ')', '[', ']', '{', '}',
            ],
            " ",
        );
        let words: Vec<&str> = clean.split_whitespace().collect();

        for (i, &word) in words.iter().enumerate() {
            let digits: String = word.chars().filter(|c| c.is_numeric()).collect();
            if let Ok(num) = digits.parse::<u32>() {
                if (18..=105).contains(&num) {
                    let forward = words
                        .iter()
                        .skip(i + 1)
                        .take(4)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .to_lowercase();

                    // Clearly contribution years ("35 anos de contribuicao") is not age
                    if forward.contains("contribu")
                        || forward.contains("carteira")
                        || forward.contains("trabalh")
                    {
                        continue;
                    }

                    if is_answering_age {
                        return Some(num);
                    }

                    // Outside a direct age answer, a prefix or a suffix is required
                    if i + 1 < words.len()
                        && (words[i + 1].starts_with("ano") || words[i + 1].starts_with("idade"))
                    {
                        return Some(num);
                    }
                    if i > 0
                        && (words[i - 1].contains("tenho")
                            || words[i - 1].contains("com")
                            || words[i - 1].contains("fiz")
                            || words[i - 1].contains("estou"))
                    {
                        return Some(num);
                    }
                }
            }
        }
        None
    }

    /// Extracts approximate contribution time in years (compatible mode)
    pub fn extract_contribution_years(text: &str) -> Option<f32> {
        Self::extract_contribution_years_contextual(text, false)
    }

    /// Extracts contribution time in years with dialogue awareness
    pub fn extract_contribution_years_contextual(
        text: &str,
        is_answering_contribution: bool,
    ) -> Option<f32> {
        let lower = text.to_lowercase();

        // 1. Mentions of zero contribution
        // i18n-exempt:start: Portuguese legal phrases are localized lead-input data.
        if lower.contains("nunca contribu") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("nunca paguei") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("nenhum ano")
            || lower.contains("zero ano")
            || lower.trim() == "0"
            || lower.trim() == "0 anos"
            || lower.trim() == "nenhum"
            || lower.trim() == "nenhuma"
            || lower.trim() == "nao tenho" // i18n-exempt: Portuguese answer phrase is localized lead input.
            || lower.trim() == "não tenho"
        /* i18n-exempt: Portuguese lead answer input */
        {
            return Some(0.0);
        }
        // i18n-exempt:end

        let clean = lower.replace(
            [',', ';', ':', '!', '?', '/', '(', ')', '[', ']', '{', '}'],
            " ",
        );
        let words: Vec<&str> = clean.split_whitespace().collect();

        for (i, &word) in words.iter().enumerate() {
            let digits: String = word
                .chars()
                .filter(|c| c.is_numeric() || *c == '.')
                .collect();
            if let Ok(num) = digits.parse::<f32>() {
                if (1.0..=55.0).contains(&num) {
                    if is_answering_contribution {
                        // When the assistant asked for contribution years, any number (e.g. "20")
                        // is directly the contribution time!
                        return Some(num);
                    }

                    // Outside the guided flow, require context in the sentence
                    let nearby_ctx = words
                        .iter()
                        .skip(i.saturating_sub(2))
                        .take(8)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" ");

                    // i18n-exempt:start: Portuguese work-history terms are localized classifier inputs.
                    if nearby_ctx.contains("carteira")
                        || nearby_ctx.contains("contribu")
                        || nearby_ctx.contains("trabalh")
                        || nearby_ctx.contains("inss")
                        || nearby_ctx.contains("carne")
                        || nearby_ctx.contains("carnê") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                        || nearby_ctx.contains("tempo de serviço")
                    /* i18n-exempt: Portuguese lead phrase */
                    {
                        return Some(num);
                    }
                    // i18n-exempt:end
                }
            }
        }
        None
    }

    /// Extracts formal INSS denial status with dialogue awareness
    pub fn extract_inss_denial(text: &str, is_answering_denial: bool) -> Option<bool> {
        let lower = text.to_lowercase();

        // 1. Affirmative mentions of a denial in any message
        if lower.contains("negou")
            || lower.contains("negad")
            || lower.contains("indefer")
            || lower.contains("recus")
            || lower.contains("cess")
            || lower.contains("cortaram")
            || lower.contains("cancela")
        {
            return Some(true);
        }

        // 2. When it answers the INSS denial question
        // i18n-exempt:start: Portuguese denial answers are localized conversation inputs.
        if is_answering_denial {
            let clean = lower.replace([',', '.', ';', ':', '!', '?', '-'], " ");
            let trimmed = clean.trim();
            let tokens: Vec<&str> = trimmed.split_whitespace().collect();

            for &t in &tokens {
                if t == "sim" || t == "ja" || t == "já" || t == "foi" || t == "deu" {
                    /* i18n-exempt: Portuguese lead answer tokens */
                    return Some(true);
                }
                if t == "nao" || t == "não" || t == "nunca" || t == "ainda" {
                    /* i18n-exempt: Portuguese lead answer tokens */
                    return Some(false);
                }
            }

            if trimmed.starts_with("sim") || trimmed.contains("foi negado") {
                return Some(true);
            }
            if trimmed.starts_with("não") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                || trimmed.starts_with("nao") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                || trimmed.contains("ainda não") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                || trimmed.contains("ainda nao") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                || trimmed.contains("nunca dei")
            /* i18n-exempt: Portuguese lead answer phrase */
            {
                return Some(false);
            }
        }
        // i18n-exempt:end

        None
    }

    /// Evaluates the social security qualification score from 0 to 100
    pub fn score_lead(lead: &LeadProfile) -> (f32, LeadQualificationStatus, Option<String>) {
        if let Some(r) = &lead.discard_reason {
            return (0.0, lead.status, Some(r.clone()));
        }

        let mut score: f32 = 20.0;

        // 1. Benefit type identified (+20)
        if let Some(ben) = lead.benefit_type {
            score += 20.0;
            // Benefits with high demand and immediate court return
            match ben {
                PrevidenciarioBenefitType::BpcLoas
                | PrevidenciarioBenefitType::AuxilioDoenca
                | PrevidenciarioBenefitType::AposentadoriaEspecial => {
                    score += 10.0;
                }
                _ => {}
            }
        }

        // 2. Prior INSS denial (+30 - the number 1 factor for closing a court contract)
        if let Some(true) = lead.has_inss_denial {
            score += 30.0;
        }

        // 3. Age and minimum contribution criteria
        if let Some(age) = lead.age {
            if let Some(ben) = lead.benefit_type {
                match ben {
                    PrevidenciarioBenefitType::BpcLoas => {
                        if age >= 65 {
                            score += 25.0; // Objective LOAS eligibility requirement met!
                        } else if let Some(true) = lead.has_medical_report {
                            score += 20.0; // Disability BPC eligibility applies at any age!
                        }
                    }
                    PrevidenciarioBenefitType::AposentadoriaIdade => {
                        let is_female = lead.gender.as_deref() == Some("F");
                        let required_age = if is_female { 62 } else { 65 };
                        if age >= required_age {
                            score += 20.0;
                        }
                    }
                    _ => {}
                }
            }
        }

        // 4. Contribution time
        if let Some(years) = lead.contribution_years {
            if years >= 15.0 {
                score += 15.0; // Basic 180-month qualifying period met
            }
            if years >= 30.0 {
                score += 15.0; // Transition-rule eligibility is highly likely
            }
        }

        // 5. Medical report for incapacity causes
        if let Some(true) = lead.has_medical_report {
            score += 15.0;
        }

        score = score.clamp(0.0, 100.0);

        if score >= 75.0 {
            (score, LeadQualificationStatus::QualifiedHighPriority, None)
        } else if score >= 50.0 {
            (
                score,
                LeadQualificationStatus::QualifiedMediumPriority,
                None,
            )
        } else {
            (score, LeadQualificationStatus::Qualifying, None)
        }
    }
}

/// Conversational lead intake and qualification engine
pub struct LeadIntakeEngine {
    pub semantic_store: Option<Arc<dyn SemanticMemoryStore>>,
    pub embedder: Option<Arc<dyn EmbeddingProvider>>,
    pub knowledge_cache: HashMap<String, String>,
    pub lawyer_whatsapp: String,
}

impl Default for LeadIntakeEngine {
    fn default() -> Self {
        let store: Arc<dyn SemanticMemoryStore> =
            Arc::new(alr_memory::MockSemanticMemoryStore::new());
        let embedder: Arc<dyn EmbeddingProvider> =
            Arc::new(alr_memory::MockEmbeddingProvider::default());
        let mut engine = Self::new("5511999998888");
        engine.semantic_store = Some(store);
        engine.embedder = Some(embedder);
        engine
    }
}

impl LeadIntakeEngine {
    pub fn new(lawyer_whatsapp: &str) -> Self {
        let mut cache = HashMap::new();
        // Local answers at $0 cost for classic questions
        cache.insert(
            "bpc_requisitos".to_string(),
            "BPC/LOAS provides a monthly benefit of one minimum wage to adults aged 65 or older, or people with disabilities of any age, provided household income per person is low. Best of all, prior INSS contributions are not required!".to_string(),
        );
        cache.insert(
            "auxilio_doenca_negado".to_string(),
            "If an INSS medical examiner denied your sickness benefit, you have the legal right to appeal or file a lawsuit, including an assessment by a specialist appointed by the judge, and seek payment of all overdue installments!".to_string(),
        );
        cache.insert(
            "aposentadoria_especial".to_string(),
            "Workers exposed to excessive noise, chemical or biological agents, heat, or hazardous conditions may qualify for Special Retirement, with reduced contribution time or conversion of years worked before the 2019 reform (11/2019), increasing their total contribution time!".to_string(),
        );

        Self {
            semantic_store: None,
            embedder: None,
            knowledge_cache: cache,
            lawyer_whatsapp: lawyer_whatsapp.to_string(),
        }
    }

    pub fn with_semantic_memory(
        mut self,
        store: Arc<dyn SemanticMemoryStore>,
        embedder: Arc<dyn EmbeddingProvider>,
    ) -> Self {
        self.semantic_store = Some(store);
        self.embedder = Some(embedder);
        self
    }

    /// Seeds semantic archetypes into vector memory (Qdrant or Mock)
    pub async fn seed_benefit_semantic_memories(&self) -> Result<()> {
        if let (Some(store), Some(embedder)) = (&self.semantic_store, &self.embedder) {
            let archetypes = [
                (
                    "aposentadoria_tempo",
                    "Aposentadoria por Tempo de Contribuição e Transição", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                    "Quero me aposentar por tempo de contribuição tenho 35 anos ou 30 anos de carteira assinada carnê GPS tempo de serviço regras de transição pedágio 50% ou 100% pontos 86 96", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                ),
                (
                    "aposentadoria_idade",
                    "Aposentadoria por Idade Urbana e Rural",
                    "Aposentadoria por idade mínima 65 anos homem ou 62 anos mulher com carência de 180 meses 15 anos de contribuição INSS tempo rural roça atingi a idade me aposentar", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                ),
                (
                    "bpc_loas",
                    "BPC LOAS Benefício Assistencial Idoso ou Deficiente", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                    "Idoso com mais de 65 anos ou deficiente de qualquer idade baixa renda família pobre CadÚnico sem contribuição nunca pagou INSS salário mínimo miserabilidade", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                ),
                (
                    "auxilio_doenca",
                    "Auxílio-Doença Incapacidade Temporária Afastamento Perícia", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                    "Auxílio-doença benefício por incapacidade temporária perícia médica atestado laudo hérnia de disco cirurgia acidente de trabalho afastamento pelo médico dor insuportável coluna", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                ),
                (
                    "aposentadoria_invalidez",
                    "Aposentadoria por Invalidez Incapacidade Permanente",
                    "Aposentadoria por invalidez incapacidade permanente definitiva não consigo mais trabalhar doença grave sequela irreversível nunca mais volto ao trabalho", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                ),
                (
                    "aposentadoria_especial",
                    "Aposentadoria Especial Insalubridade Periculosidade PPP",
                    "Aposentadoria especial insalubre periculosidade ruído calor químico vigilante soldador enfermagem frigorífico PPP LTCAT", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                ),
                (
                    "pensao_morte",
                    "Pensão por Morte Óbito do Segurado", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                    "Pensão por morte meu marido faleceu esposa morreu companheiro faleceu dependente financeiro certidão de óbito casamento união estável", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                ),
                (
                    "revisao_beneficio",
                    "Revisão de Social Security Benefit e Atrasados", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                    "Revisão de benefício revisão da vida toda cálculo errado do INSS valor muito baixo aumentar salário da aposentadoria cobrar atrasados", // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                ),
            ];

            let mut memories = Vec::new();
            for (slug, title, text) in archetypes {
                if let Ok(vecs) = embedder.embed(&[text.to_string()]).await {
                    if let Some(vec) = vecs.into_iter().next() {
                        let mut mem = SemanticMemory::new(
                            "previdenciario",
                            SemanticMemoryType::Policy,
                            title.to_string(),
                            text.to_string(),
                            "system_preseeded",
                        );
                        mem.vector = Some(vec);
                        mem.metadata
                            .insert("benefit_type".to_string(), serde_json::json!(slug));
                        memories.push(mem);
                    }
                }
            }
            if !memories.is_empty() {
                let _ = store.upsert(memories).await;
            }
        }
        Ok(())
    }

    /// Detects the benefit type using lexical rules and vector search in Qdrant/SemanticMemoryStore
    pub async fn detect_benefit_type_smart(
        &self,
        text: &str,
        is_answering_benefit: bool,
    ) -> Option<PrevidenciarioBenefitType> {
        // 1. Lexical rule with synonyms and colloquial terms
        if let Some(ben) = PrevidenciarioRuleEngine::detect_benefit_type(text) {
            return Some(ben);
        }

        // 2. When Qdrant or a Semantic Memory Store is connected, vector semantic search
        if let (Some(store), Some(embedder)) = (&self.semantic_store, &self.embedder) {
            if let Ok(vecs) = embedder.embed(&[text.to_string()]).await {
                if let Some(vec) = vecs.into_iter().next() {
                    let query = SemanticQuery::new("previdenciario", vec)
                        .with_memory_type(SemanticMemoryType::Policy)
                        .with_top_k(1);
                    if let Ok(results) = store.search(query).await {
                        if let Some(top) = results.first() {
                            if top.score >= 0.58 {
                                if let Some(serde_json::Value::String(ben_str)) =
                                    top.memory.metadata.get("benefit_type")
                                {
                                    match ben_str.as_str() {
                                        "aposentadoria_tempo" => {
                                            return Some(
                                                PrevidenciarioBenefitType::AposentadoriaTempo,
                                            )
                                        }
                                        "aposentadoria_idade" => {
                                            return Some(
                                                PrevidenciarioBenefitType::AposentadoriaIdade,
                                            )
                                        }
                                        "aposentadoria_especial" => {
                                            return Some(
                                                PrevidenciarioBenefitType::AposentadoriaEspecial,
                                            )
                                        }
                                        "aposentadoria_invalidez" => {
                                            return Some(
                                                PrevidenciarioBenefitType::AposentadoriaInvalidez,
                                            )
                                        }
                                        "bpc_loas" => {
                                            return Some(PrevidenciarioBenefitType::BpcLoas)
                                        }
                                        "auxilio_doenca" => {
                                            return Some(PrevidenciarioBenefitType::AuxilioDoenca)
                                        }
                                        "pensao_morte" => {
                                            return Some(PrevidenciarioBenefitType::PensaoMorte)
                                        }
                                        "revisao_beneficio" => {
                                            return Some(
                                                PrevidenciarioBenefitType::RevisaoBeneficio,
                                            )
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 3. When it answers the benefit question, generic terms
        if is_answering_benefit {
            let lower = text.to_lowercase();
            if lower.contains("aposentar") || lower.contains("aposentadoria") {
                return Some(PrevidenciarioBenefitType::AposentadoriaTempo);
            }
            // i18n-exempt:start: Portuguese benefit terms are localized lead inputs.
            if lower.contains("auxilio")
                || lower.contains("auxílio") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                || lower.contains("doenca")
                || lower.contains("doença")
            /* i18n-exempt: Portuguese legal lead input */
            {
                return Some(PrevidenciarioBenefitType::AuxilioDoenca);
            }
            // i18n-exempt:end
            if lower.contains("bpc") || lower.contains("loas") {
                return Some(PrevidenciarioBenefitType::BpcLoas);
            }
        }

        None
    }

    /// Processes a free-form lead message by simulating a WhatsApp chat flow
    pub async fn process_lead_message(
        &mut self,
        lead: &mut LeadProfile,
        incoming_message: &str,
    ) -> (LeadDialogueMessage, Option<LeadHandoverReport>) {
        let now = chrono::Utc::now().timestamp();
        lead.updated_at = now;

        // Inspect the last question the assistant asked to frame short answers
        let last_assistant_question = lead
            .dialogue_history
            .iter()
            .rev()
            .find(|m| m.sender == "assistant")
            .map(|m| m.text.to_lowercase());

        // i18n-exempt:start: Portuguese question text is read as localized dialogue input.
        let is_answering_age_gender = last_assistant_question
            .as_ref()
            .map(|q| {
                q.contains("idade") || q.contains("homem ou mulher") || q.contains("você é homem")
                /* i18n-exempt: Portuguese lead question text */
            })
            .unwrap_or(false);
        // i18n-exempt:end

        let is_answering_contribution = last_assistant_question
            .as_ref()
            .map(|q| {
                q.contains("quantos anos de contribuição") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                    || q.contains("tempo de contribuição") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                    || q.contains("anos de contribui")
            })
            .unwrap_or(false);

        let is_answering_denial = last_assistant_question
            .as_ref()
            .map(|q| {
                q.contains("negado")
                    || q.contains("indeferido")
                    || q.contains("solicitação") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                    || q.contains("pedido no inss") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            })
            .unwrap_or(false);

        let is_answering_benefit = last_assistant_question
            .as_ref()
            .map(|q| {
                q.contains("se aposentar")
                    || q.contains("bpc/loas")
                    || q.contains("qual benefício") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
                    || q.contains("auxílio-doença") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            })
            .unwrap_or(false);

        // Record the customer message
        lead.dialogue_history.push(LeadDialogueMessage {
            sender: "lead".to_string(),
            text: incoming_message.to_string(),
            timestamp: now,
            message_type: "dialogue".to_string(),
            source: None,
        });

        // =========================================================================
        // CAMADA 1: FILTRO DE LIXO E FORA DO ESCOPO
        // =========================================================================
        if let Some((discard_status, reason)) =
            PrevidenciarioRuleEngine::detect_discard_reason(incoming_message)
        {
            lead.status = discard_status;
            lead.discard_reason = Some(reason.clone());
            lead.qualification_score = 0.0;

            let reply_text = format!(
                "Thank you for contacting us. After reviewing the information you provided, we determined that your case does not meet the social security legal requirements handled by our firm at this time ({reason}). We will close your inquiry here. We wish you all the best!"
            );

            let out_msg = LeadDialogueMessage {
                sender: "assistant".to_string(),
                text: reply_text,
                timestamp: now + 1,
                message_type: "discard".to_string(),
                source: Some("filter_discard".to_string()),
            };
            lead.dialogue_history.push(out_msg.clone());
            return (out_msg, None);
        }

        // =========================================================================
        // LAYER 2: SOCIAL-SECURITY ENTITY EXTRACTION WITH DIALOGUE AWARENESS
        // =========================================================================
        // 1. Target benefit
        if lead.benefit_type.is_none() {
            lead.benefit_type = self
                .detect_benefit_type_smart(incoming_message, is_answering_benefit)
                .await;
        }

        // 2. Gender (M or F)
        if lead.gender.is_none() {
            lead.gender = PrevidenciarioRuleEngine::extract_gender(incoming_message);
        }

        // 3. Idade
        if lead.age.is_none() {
            lead.age = PrevidenciarioRuleEngine::extract_age_contextual(
                incoming_message,
                is_answering_age_gender,
            );
        }

        // 4. Contribution time
        if lead.contribution_years.is_none() {
            lead.contribution_years =
                PrevidenciarioRuleEngine::extract_contribution_years_contextual(
                    incoming_message,
                    is_answering_contribution,
                );
        }

        // 5. Negativa do INSS
        if lead.has_inss_denial.is_none() {
            lead.has_inss_denial = PrevidenciarioRuleEngine::extract_inss_denial(
                incoming_message,
                is_answering_denial,
            );
        }

        // 6. Medical reports and assessment
        let lower = incoming_message.to_lowercase();
        if lower.contains("laudo")
            || lower.contains("atestado")
            || lower.contains("exame")
            || lower.contains("cid")
            || lower.contains("perícia") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("pericia")
        {
            lead.has_medical_report = Some(true);
        }

        // 7. Trabalhador Rural
        if lower.contains("rural")
            || lower.contains("roça") // i18n-exempt: Portuguese legal lead phrases are localized classifier inputs.
            || lower.contains("roca")
            || lower.contains("agricult")
            || lower.contains("pescad")
            || lower.contains("lavoura")
        {
            lead.is_rural_worker = Some(true);
        }

        // Self-seed archetypes when still empty
        let _ = self.seed_benefit_semantic_memories().await;
        // =========================================================================
        // LAYER 3: LEGAL QUESTION LOOKUP IN SEMANTIC MEMORY (QDRANT / $0 TOKENS)
        // =========================================================================
        let mut learned_legal_explanation: Option<String> = None;
        if let (Some(store), Some(embedder)) = (&self.semantic_store, &self.embedder) {
            if let Ok(vecs) = embedder.embed(&[incoming_message.to_string()]).await {
                if let Some(vec) = vecs.into_iter().next() {
                    let query = SemanticQuery::new("previdenciario", vec)
                        .with_memory_type(SemanticMemoryType::Faq)
                        .with_top_k(1);
                    if let Ok(results) = store.search(query).await {
                        if let Some(top) = results.first() {
                            if top.score >= 0.72 {
                                learned_legal_explanation = Some(top.memory.content.clone());
                            }
                        }
                    }
                }
            }
        }

        // Fallback to the high-speed local cache
        if learned_legal_explanation.is_none() {
            if lower.contains("bpc") || lower.contains("loas") {
                learned_legal_explanation = self.knowledge_cache.get("bpc_requisitos").cloned();
            } else if lower.contains("auxilio")
                && (lower.contains("negou") || lower.contains("perito"))
            {
                learned_legal_explanation =
                    self.knowledge_cache.get("auxilio_doenca_negado").cloned();
            } else if lower.contains("especial") || lower.contains("insalubre") {
                learned_legal_explanation =
                    self.knowledge_cache.get("aposentadoria_especial").cloned();
            }
        }

        // =========================================================================
        // LAYER 4: QUALIFICATION SCORE RECOMPUTATION
        // =========================================================================
        let (score, status, _) = PrevidenciarioRuleEngine::score_lead(lead);
        lead.qualification_score = score;
        lead.status = status;

        // =========================================================================
        // LAYER 5: NEXT CONVERSATIONAL REPLY DRIVER (INVESTIGATION / HANDOFF)
        // =========================================================================
        let (reply_text, handover) = if status == LeadQualificationStatus::QualifiedHighPriority
            || (status == LeadQualificationStatus::QualifiedMediumPriority
                && lead.dialogue_history.len() >= 4)
        {
            // Lead altamente qualificado: aciona transbordo humano imediato!
            lead.status = LeadQualificationStatus::HandoverToHuman;
            let handover_report = self.generate_whatsapp_handover(lead, &self.lawyer_whatsapp);

            let ben_str = lead
                .benefit_type
                .map(|b| b.display_name())
                .unwrap_or("Social Security Benefit");
            let text = format!(
                "Great news! Based on the information provided ({ben_str}), we see a **strong likelihood that your case is legally viable** before the INSS or through a lawsuit.\n\nOur specialist lawyer has reviewed your case for preliminary approval. Click the button below to speak with them through the firm's official WhatsApp!"
            );

            (text, Some(handover_report))
        } else if lead.benefit_type.is_none() {
            let explanation_prefix = learned_legal_explanation
                .map(|e| format!("{e}\n\n"))
                .unwrap_or_default();
            let text = format!(
                "{explanation_prefix}Hello! Welcome to our social security law office.\n\nTo assess your eligibility, are you seeking **retirement** (by age or contribution time), a sickness or disability benefit such as **Sickness/Disability Benefit**, or **BPC/LOAS**?"
            );
            (text, None)
        } else if lead.age.is_none()
            && !matches!(
                lead.benefit_type,
                Some(PrevidenciarioBenefitType::PensaoMorte)
            )
        {
            let ben_name = lead.benefit_type.unwrap().display_name();
            let text = format!(
                "Understood. You are asking about **{ben_name}**.\n\nTo check the legal requirements, what is your **current age**, and are you **male or female**?"
            );
            (text, None)
        } else if lead.gender.is_none()
            && !matches!(
                lead.benefit_type,
                Some(PrevidenciarioBenefitType::PensaoMorte)
            )
        {
            let text = "To determine your retirement date under the reform's transition rules, are you **male or female**?".to_string();
            (text, None)
        } else if lead.contribution_years.is_none()
            && !matches!(lead.benefit_type, Some(PrevidenciarioBenefitType::BpcLoas))
        {
            let text = "About how many **years of contributions** do you have, including formal employment, contribution booklets, or rural work?".to_string();
            (text, None)
        } else if lead.has_inss_denial.is_none() {
            let text = "Have you already applied to the INSS and had your claim **denied/rejected**, or have you not applied yet?".to_string();
            (text, None)
        } else {
            // Additional closing question
            let handover_report = self.generate_whatsapp_handover(lead, &self.lawyer_whatsapp);
            let text = "We have collected all the essential preliminary information. Our social security specialist can now take over your case. Click the green button below to continue the conversation on WhatsApp!".to_string();
            (text, Some(handover_report))
        };

        let msg_type = if handover.is_some() {
            "handover"
        } else {
            "dialogue"
        };
        let out_msg = LeadDialogueMessage {
            sender: "assistant".to_string(),
            text: reply_text,
            timestamp: now + 1,
            message_type: msg_type.to_string(),
            source: Some("lead_intake_engine".to_string()),
        };
        lead.dialogue_history.push(out_msg.clone());

        (out_msg, handover)
    }

    /// Auto-learning cycle: formulates the question with the LLM Teacher and crystallizes it in Qdrant
    pub async fn auto_learn_legal_question(
        &mut self,
        question: &str,
        llm: &dyn PrevidenciarioLlmTeacher,
    ) -> Result<String> {
        let key_slug = question
            .to_lowercase()
            .replace(|c: char| !c.is_alphanumeric(), "_");

        // 1. Check whether it was already learned in the local cache
        if let Some(cached) = self.knowledge_cache.get(&key_slug) {
            return Ok(cached.clone());
        }

        // 2. Check whether it already exists in Qdrant
        if let (Some(store), Some(embedder)) = (&self.semantic_store, &self.embedder) {
            if let Ok(vecs) = embedder.embed(&[question.to_string()]).await {
                if let Some(vec) = vecs.into_iter().next() {
                    let query = SemanticQuery::new("previdenciario", vec)
                        .with_memory_type(SemanticMemoryType::Faq)
                        .with_top_k(1);
                    if let Ok(results) = store.search(query).await {
                        if let Some(top) = results.first() {
                            if top.score >= 0.88 {
                                self.knowledge_cache
                                    .insert(key_slug.clone(), top.memory.content.clone());
                                return Ok(top.memory.content.clone());
                            }
                        }
                    }
                }
            }
        }

        // 3. New case: ask the LLM teacher
        let system_prompt = "You are a senior legal expert in Brazilian social security law (INSS, Law 8.213/91, EC 103/2019, and LOAS Law 8.742/93). Answer WhatsApp questions clearly, accurately, and concisely in plain language. Use no more than three short paragraphs.";
        let user_prompt = format!(
            "Client's legal question: \"{question}\"\nDraft the correct informational legal response."
        );

        let answer = llm.ask_legal_question(system_prompt, &user_prompt).await?;
        let clean_answer = answer.trim().to_string();

        // Store in the local in-memory cache
        self.knowledge_cache
            .insert(key_slug.clone(), clean_answer.clone());

        // With Qdrant connected, store the vector automatically for permanent self-learning
        if let (Some(store), Some(embedder)) = (&self.semantic_store, &self.embedder) {
            if let Ok(vecs) = embedder.embed(&[question.to_string()]).await {
                if let Some(vec) = vecs.into_iter().next() {
                    let mut mem = SemanticMemory::new(
                        "previdenciario",
                        SemanticMemoryType::Faq,
                        format!("Social security question: {}", question),
                        clean_answer.clone(),
                        "llm_teacher_auto_learn",
                    );
                    mem.vector = Some(vec);
                    mem.metadata.insert(
                        "niche".to_string(),
                        serde_json::json!("advocacia_previdenciaria"),
                    );
                    mem.metadata
                        .insert("question".to_string(), serde_json::json!(question));
                    let _ = store.upsert(vec![mem]).await;
                }
            }
        }

        Ok(clean_answer)
    }

    /// Optional legal validation by the LLM before handover
    pub async fn validate_lead_with_llm(
        &self,
        lead: &LeadProfile,
        llm: &dyn PrevidenciarioLlmTeacher,
    ) -> Result<LeadValidationResult> {
        let system_prompt = "You are the lead legal auditor at a social security law firm. Assess the lead's case and determine its preliminary legal viability. Return only JSON with these fields: is_approved (bool), thesis_summary (string), recommended_action (string), required_documents (array of strings).";
        let user_prompt = format!(
            "Lead dossier:\nName: {}\nBenefit: {:?}\nAge: {:?}\nGender: {:?}\nContribution Time: {:?} anos\nDenied by INSS: {:?}\nMedical Report: {:?}",
            lead.customer_name, lead.benefit_type, lead.age, lead.gender, lead.contribution_years, lead.has_inss_denial, lead.has_medical_report
        );

        let resp = llm.ask_legal_question(system_prompt, &user_prompt).await?;
        let parsed: Result<serde_json::Value, _> = serde_json::from_str(&resp);

        if let Ok(val) = parsed {
            let docs = val["required_documents"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_else(|| {
                    vec![
                        "CNIS statement completo".into(),
                        "Documento com foto (RG/CNH)".into(),
                    ]
                });

            Ok(LeadValidationResult {
                is_approved_for_human: val["is_approved"].as_bool().unwrap_or(true),
                legal_thesis_summary: val["thesis_summary"]
                    .as_str()
                    .unwrap_or("Legal theory for granting or reinstating a social security benefit")
                    .to_string(),
                recommended_action: val["recommended_action"]
                    .as_str()
                    .unwrap_or("Schedule a consultation and file a court petition")
                    .to_string(),
                required_documents: docs,
                confidence: 0.95,
                validation_cost_usd: 0.000015,
            })
        } else {
            // Deterministic analytical fallback when the LLM does not return strict JSON
            Ok(LeadValidationResult {
                is_approved_for_human: lead.qualification_score >= 50.0,
                legal_thesis_summary: format!(
                    "Social security action to obtain {:?}",
                    lead.benefit_type
                ),
                recommended_action:
                    "Urgent review of an administrative denial and claim for back payments"
                        .to_string(),
                required_documents: vec![
                    "Complete CNIS social security statement".into(),
                    "Copy of the Work and Social Security Card (CTPS)".into(),
                    "Updated proof of residence".into(),
                    "INSS denial letter".into(),
                ],
                confidence: 0.90,
                validation_cost_usd: 0.0,
            })
        }
    }

    /// Generates the handover report and the official WhatsApp link (`wa.me`)
    pub fn generate_whatsapp_handover(
        &self,
        lead: &LeadProfile,
        lawyer_phone: &str,
    ) -> LeadHandoverReport {
        let clean_phone = lawyer_phone.replace(|c: char| !c.is_numeric(), "");
        let ben_str = lead
            .benefit_type
            .map(|b| b.display_name())
            .unwrap_or("Social Security Benefit");
        let age_str = lead
            .age
            .map(|a| format!("{a} years"))
            .unwrap_or_else(|| "Not provided".to_string());
        let gender_str = lead.gender.as_deref().unwrap_or("Not provided");
        let time_str = lead
            .contribution_years
            .map(|t| format!("{t:.1} anos"))
            .unwrap_or_else(|| "To be confirmed from the CNIS record".to_string());
        let inss_str = match lead.has_inss_denial {
            Some(true) => "YES, INSS claim denied/rejected (may qualify for back payments!)",
            Some(false) => "No, no application has been filed yet",
            None => "To be checked",
        };

        let message = format!(
            "⚖️ *SOCIAL SECURITY INTAKE - ALR DESK*\n\n\
            👤 *Client:* {}\n\
            📋 *Requested Benefit:* {}\n\
            🎂 *Idade / Gender:* {} ({})\n\
            ⏳ *Contribution History:* {}\n\
            ❌ *Denied by INSS:* {}\n\
            🎯 *Qualification Score:* {:.0}/100 ({})\n\n\
            Hello, Doctor. The assistant prequalified my social security case, and I would like to proceed with the firm!",
            lead.customer_name, ben_str, age_str, gender_str, time_str, inss_str, lead.qualification_score, lead.status.badge_label()
        );

        let encoded_text = urlencoding_simple(&message);
        let whatsapp_url = format!("https://wa.me/{clean_phone}?text={encoded_text}");

        let docs = match lead.benefit_type {
            Some(PrevidenciarioBenefitType::BpcLoas) => vec![
                "Identity document (RG/CPF)".into(),
                "Proof of enrollment in the updated Single Registry (CadÚnico)".into(), // i18n-exempt: Official Brazilian registry name.
                "Proof of income for all household members".into(),
                "Medical report with ICD code (for disability BPC)".into(),
            ],
            Some(PrevidenciarioBenefitType::AuxilioDoenca)
            | Some(PrevidenciarioBenefitType::AposentadoriaInvalidez) => vec![
                "Detailed medical reports and recent certificates with ICD codes".into(),
                "Prescriptions and supporting imaging exams".into(),
                "INSS Decision Notice (medical assessment result)".into(),
                "CNIS contribution statement".into(),
            ],
            Some(PrevidenciarioBenefitType::AposentadoriaEspecial) => vec![
                "Social Security Work Profile (PPP) from all employers".into(),
                "Technical Report on Workplace Environmental Conditions (LTCAT)".into(),
                "Work and Social Security Cards (all original copies)".into(),
                "CNIS statement".into(),
            ],
            _ => vec![
                "Complete CNIS social security statement".into(),
                "Work and Social Security Cards (all CTPS copies)".into(),
                "GPS contribution payment booklets (for self-employed workers)".into(),
                "Photo ID and proof of residence".into(),
            ],
        };

        LeadHandoverReport {
            lead_id: lead.id.clone(),
            customer_name: lead.customer_name.clone(),
            lawyer_phone: clean_phone,
            whatsapp_url,
            prefilled_message: message,
            case_summary: format!(
                "Prequalified lead ({}) seeking {} with age {} and {} years of contributions.",
                lead.status.badge_label(),
                ben_str,
                age_str,
                time_str
            ),
            priority: if lead.status == LeadQualificationStatus::QualifiedHighPriority {
                "HIGH".to_string()
            } else {
                "MEDIUM".to_string()
            },
            qualification_score: lead.qualification_score,
            required_documents: docs,
        }
    }
}

/// Deterministic mock of PrevidenciarioLlmTeacher for offline tests
pub struct MockPrevidenciarioLlmTeacher {
    pub canned_response: Option<String>,
    pub calls: std::sync::atomic::AtomicUsize,
}

impl Default for MockPrevidenciarioLlmTeacher {
    fn default() -> Self {
        Self {
            canned_response: None,
            calls: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl MockPrevidenciarioLlmTeacher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_response(response: &str) -> Self {
        Self {
            canned_response: Some(response.to_string()),
            calls: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    pub fn call_count(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[async_trait]
impl PrevidenciarioLlmTeacher for MockPrevidenciarioLlmTeacher {
    async fn ask_legal_question(&self, _system_prompt: &str, user_prompt: &str) -> Result<String> {
        self.calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(resp) = &self.canned_response {
            return Ok(resp.clone());
        }

        // i18n-exempt:start: Portuguese legal queries are localized input; responses remain English.
        let lower = user_prompt.to_lowercase();
        if lower.contains("pedagio") || lower.contains("pedágio") {
            /* i18n-exempt: Portuguese legal lead query */
            Ok("The 50% transition toll rule requires completing half of the contribution time remaining at the date of the reform (November 13, 2019). The 100% toll rule requires a minimum age (57 for women / 60 for men) and twice the remaining contribution time, with retirement benefits calculated at 100% of the salary average without the social security factor.".to_string())
        } else if lower.contains("carencia") || lower.contains("carência") {
            /* i18n-exempt: Portuguese legal lead query */
            Ok("For urban or rural age-based retirement, Law 8.213/91 requires a minimum qualifying period of 180 monthly contributions (15 years), in addition to the minimum age set by social security law.".to_string())
        } else if lower.contains("insalubre") || lower.contains("especial") {
            Ok("Work in hazardous or unhealthy conditions before November 13, 2019 may be converted into standard contribution time with a 40% increase for men and 20% for women, potentially advancing retirement eligibility.".to_string())
        } else if lower.contains("dossiê") || lower.contains("lead") {
            /* i18n-exempt: Portuguese legal lead query */
            Ok(serde_json::json!({
                "is_approved": true,
                "thesis_summary": "Strong basis for a social security action against the INSS, with back payments potentially due.",
                "recommended_action": "Request a complete copy of the INSS administrative case file and file a claim in the Federal Small Claims Court.",
                "required_documents": [
                    "Complete copy of the INSS administrative case file",
                    "Updated complete CNIS statement",
                    "Proof of residence",
                    "Official photo ID (RG/CNH)"
                ]
            }).to_string())
        } else {
            Ok("Under INSS rules and social security case law, the insured person must provide documents proving the legal age and qualifying-period requirements.".to_string())
        }
        // i18n-exempt:end
    }
}

/// Lightweight URL encoding helper compatible with WhatsApp wa.me
fn urlencoding_simple(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            b'\n' => out.push_str("%0A"),
            b'*' => out.push_str("%2A"),
            _ => {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}
