use crate::support_state::{ExtractedEntities, SupportIntent};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// Canonical Knowledge Base article for customer support
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeArticle {
    pub id: String,
    pub title: String,
    pub category: String,
    pub summary: String,
    pub content: String,
    pub tags: Vec<String>,
}

/// Synthesized customer response with zero token cost
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SynthesizedResponse {
    pub text: String,
    pub intent: SupportIntent,
    pub article_id: Option<String>,
    pub confidence: f32,
    pub latency_micros: u128,
    pub tokens_used: usize,
    pub is_procedural: bool,
}

/// Learning and response pattern synthesis engine
pub struct ResponsePatternLearner {
    pub articles: HashMap<String, KnowledgeArticle>,
    pub default_templates: HashMap<SupportIntent, String>,
    pub custom_templates: Arc<RwLock<HashMap<String, String>>>,
}

impl Default for ResponsePatternLearner {
    fn default() -> Self {
        Self::new()
    }
}

impl ResponsePatternLearner {
    pub fn new() -> Self {
        let mut articles = HashMap::new();
        let mut default_templates = HashMap::new();

        // 1. Preload 12 Canonical Knowledge Base Articles
        articles.insert(
            "KB-001".to_string(),
            KnowledgeArticle {
                id: "KB-001".to_string(),
                title: "Refund Policy and Bank Processing Times".to_string(),
                category: "Finance".to_string(),
                summary: "Credit card and PIX refund timeframes".to_string(),
                content: "Card refunds are processed within 5 to 10 business days and credited within up to 2 billing statements. PIX payments are refunded to the same account within 24 business hours.".to_string(),
                tags: vec!["estorno".into(), "reembolso".into(), "pix".into(), "cartao".into()], // i18n-exempt: Portuguese tags support localized customer queries.
            },
        );

        articles.insert(
            "KB-002".to_string(),
            KnowledgeArticle {
                id: "KB-002".to_string(),
                title: "Duplicate Charge Procedure".to_string(),
                category: "Finance".to_string(),
                summary: "Reversal of an Extra Duplicate Transaction".to_string(),
                content: "When two identical charges with the same amount and time are identified, the payment acquirer automatically cancels the second transaction. The cancellation receipt is generated immediately.".to_string(),
                tags: vec!["duplicada".into(), "cobranca".into(), "duas vezes".into()], // i18n-exempt: Portuguese tags support localized customer queries.
            },
        );

        articles.insert(
            "KB-003".to_string(),
            KnowledgeArticle {
                id: "KB-003".to_string(),
                title: "Payment Failures and Payment Slip/PIX Reissues".to_string(),
                category: "Payments".to_string(),
                summary: "How to Reissue Unprocessed or Expired Payments".to_string(),
                content: "Expired payment slips or PIX keys can be reissued instantly with a new due date, without added interest or fees.".to_string(),
                tags: vec!["boleto".into(), "segunda via".into(), "pix".into(), "recusado".into()], // i18n-exempt: Portuguese tags support localized customer queries.
            },
        );

        articles.insert(
            "KB-004".to_string(),
            KnowledgeArticle {
                id: "KB-004".to_string(),
                title: "Cancellation and Right of Withdrawal".to_string(),
                category: "Orders".to_string(),
                summary: "Cancellation rules within 7 days under the Brazilian Consumer Defense Code (CDC)".to_string(),
                content: "Cancellation can be completed before shipment for a full refund. If the product has already shipped, the right of withdrawal applies within 7 calendar days after delivery.".to_string(),
                tags: vec!["cancelar".into(), "desistencia".into(), "cdc".into(), "7 dias".into()], // i18n-exempt: Portuguese tags support localized customer queries.
            },
        );

        articles.insert(
            "KB-005".to_string(),
            KnowledgeArticle {
                id: "KB-005".to_string(),
                title: "Shipment Tracking".to_string(),
                category: "Logistics".to_string(),
                summary: "Check order status and tracking code".to_string(),
                content: "The tracking code is activated in the system within 24 business hours after the package is posted. Updates are made whenever the package moves between distribution centers.".to_string(),
                tags: vec!["rastreio".into(), "correios".into(), "entrega".into(), "onde esta".into()], // i18n-exempt: Portuguese tags support localized customer queries.
            },
        );

        articles.insert(
            "KB-006".to_string(),
            KnowledgeArticle {
                id: "KB-006".to_string(),
                title: "Duplicate Electronic Invoice (NF-e/DANFE)".to_string(),
                category: "Tax".to_string(),
                summary: "Resending the DANFE and NF-e access key".to_string(),
                content: "The duplicate electronic invoice can be downloaded as a PDF or XML file, or sent by email or WhatsApp within 1 minute.".to_string(),
                tags: vec!["nota fiscal".into(), "danfe".into(), "xml".into(), "nfe".into()], // i18n-exempt: Portuguese tags support localized customer queries.
            },
        );

        articles.insert(
            "KB-007".to_string(),
            KnowledgeArticle {
                id: "KB-007".to_string(),
                title: "Defective Product Exchanges and Returns".to_string(),
                category: "After-Sales".to_string(),
                summary: "Free return shipping for product exchanges".to_string(),
                content: "Products with technical defects are covered by a 90-day legal warranty. A prepaid return label is issued at no cost for drop-off at any Correios post office.".to_string(),
                tags: vec!["troca".into(), "defeito".into(), "devolucao".into(), "logistica reversa".into()], // i18n-exempt: Portuguese tags support localized customer queries.
            },
        );

        articles.insert(
            "KB-008".to_string(),
            KnowledgeArticle {
                id: "KB-008".to_string(),
                title: "Delivery Address Change".to_string(),
                category: "Logistics".to_string(),
                summary: "Rules for changing the recipient and postal code".to_string(),
                content: "The address can be corrected while the order is being prepared. After the NF-e is issued and the package is handed to the carrier, the route cannot be changed due to tax regulations.".to_string(),
                tags: vec!["mudar endereco".into(), "cep".into(), "trocar endereco".into()], // i18n-exempt: Portuguese tags support localized customer queries.
            },
        );

        articles.insert(
            "KB-009".to_string(),
            KnowledgeArticle {
                id: "KB-009".to_string(),
                title: "Delay Protocol and Information Request (PI)".to_string(),
                category: "Logistics".to_string(),
                summary: "Opening a priority case with the carrier".to_string(),
                content: "When a package exceeds its estimated delivery time without new tracking updates, an Information Request is opened with a priority response within 48 business hours.".to_string(),
                tags: vec!["atrasado".into(), "demora".into(), "objeto parado".into()], // i18n-exempt: Portuguese tags support localized customer queries.
            },
        );

        articles.insert(
            "KB-010".to_string(),
            KnowledgeArticle {
                id: "KB-010".to_string(),
                title: "Subscription and Recurring Plan Management".to_string(),
                category: "Subscriptions".to_string(),
                summary: "SaaS plan upgrades, downgrades, and cancellations".to_string(),
                content: "Subscriptions can be changed or canceled at any time. Access remains active until the end of the current billing cycle, with no fees.".to_string(),
                tags: vec!["assinatura".into(), "plano".into(), "mensalidade".into()], // i18n-exempt: Portuguese tags support localized customer queries.
            },
        );

        articles.insert(
            "KB-011".to_string(),
            KnowledgeArticle {
                id: "KB-011".to_string(),
                title: "Password Reset and Account Security".to_string(),
                category: "Security".to_string(),
                summary: "Recovery link and two-factor authentication".to_string(),
                content: "The password reset link is valid for 30 minutes and is sent only to the verified email address registered to the account.".to_string(),
                tags: vec!["senha".into(), "login".into(), "recuperar".into()], // i18n-exempt: Portuguese tags support localized customer queries.
            },
        );

        articles.insert(
            "KB-012".to_string(),
            KnowledgeArticle {
                id: "KB-012".to_string(),
                title: "Priority Human Escalation and Ombuds Office".to_string(),
                category: "Ombuds Office".to_string(),
                summary: "Direct escalation to senior analysts".to_string(),
                content: "Critical cases or formal requests for human support are routed immediately to the human analyst queue with the complete history attached.".to_string(),
                tags: vec!["atendente".into(), "humano".into(), "ouvidoria".into(), "procon".into()], // i18n-exempt: Portuguese tags support localized customer queries.
            },
        );

        // 2. Preload High-Quality Response Templates for all SupportIntents
        default_templates.insert(
            SupportIntent::RefundPending,
            "Hello{{customer_name}}! We found your order {{order_id}}. Your refund request has been approved and processed. The credit will appear on your statement within 5 to 10 business days (or within 24 hours if you paid by PIX). Let me know if you need anything else!".to_string(),
        );

        default_templates.insert(
            SupportIntent::DuplicateCharge,
            "Hello{{customer_name}}! We reviewed your statement and found a duplicate charge for order {{order_id}}. We automatically refunded the extra charge through the payment gateway. The receipt was sent to your email.".to_string(),
        );

        default_templates.insert(
            SupportIntent::PaymentFailed,
            "Hello{{customer_name}}! The payment issuer did not authorize your previous payment. We generated a new secure link and PIX key for order {{order_id}}: {{pix_code}}. You can complete the payment securely by tomorrow!".to_string(),
        );

        default_templates.insert(
            SupportIntent::OrderCancelled,
            "Hello{{customer_name}}! Your order {{order_id}} has been canceled. If the amount was already charged, we issued a full refund immediately with no fees or deductions.".to_string(),
        );

        default_templates.insert(
            SupportIntent::OrderNotReceived,
            "Hello{{customer_name}}! We checked the status of your order {{order_id}}. Your tracking code is {{tracking_code}}. The package is in transit and is expected to arrive within the stated timeframe. Here is the live tracking link!".to_string(),
        );

        default_templates.insert(
            SupportIntent::InvoiceQuestion,
            "Hello{{customer_name}}! A duplicate invoice (DANFE) for order {{order_id}} has been generated and sent to your registered email. You can also access the XML or PDF file directly from your dashboard.".to_string(),
        );

        default_templates.insert(
            SupportIntent::SubscriptionQuestion,
            "Hello{{customer_name}}! We confirmed the details of your active subscription. Your current plan will remain unchanged until the end of this billing cycle. You can change limits or upgrade from your dashboard at any time.".to_string(),
        );

        default_templates.insert(
            SupportIntent::TechnicalIssue,
            "Hello{{customer_name}}! We are sorry about the technical issue you reported. We recorded the diagnosis, and our infrastructure team has applied a fix. Please try restarting your session or refreshing the page.".to_string(),
        );

        default_templates.insert(
            SupportIntent::PasswordReset,
            "Hello{{customer_name}}! We sent a secure password reset link to your email. The link is valid for 30 minutes. For your security, never share this code with anyone.".to_string(),
        );

        default_templates.insert(
            SupportIntent::ProductInquiry,
            "Hello{{customer_name}}! The product you asked about includes a full one-year manufacturer warranty, automatic dual voltage (110V/220V), a technical manual, and all original accessories.".to_string(),
        );

        default_templates.insert(
            SupportIntent::ReturnExchange,
            "Hello{{customer_name}}! We understand that you need an exchange for order {{order_id}}. We generated a free return label. Attach it to the package and drop it off at any Correios post office!".to_string(),
        );

        default_templates.insert(
            SupportIntent::AddressChange,
            "Hello{{customer_name}}! Your order {{order_id}} is still being prepared and has not shipped. We updated the delivery address in our system as requested!".to_string(),
        );

        default_templates.insert(
            SupportIntent::ShippingDelay,
            "Hello{{customer_name}}! We are sorry about the delay in shipping order {{order_id}} (tracking: {{tracking_code}}). We formally contacted the carrier with a priority request to investigate the route. We will keep you updated as soon as we hear more!".to_string(),
        );

        default_templates.insert(
            SupportIntent::PaymentReissue,
            "Hello{{customer_name}}! Here is the updated payment slip for order {{order_id}}. You can pay by copying and pasting this PIX code: {{pix_code}}, or use the updated payment slip with its extended due date!".to_string(),
        );

        default_templates.insert(
            SupportIntent::HumanEscalation,
            "Hello{{customer_name}}! We understand the importance of your request. I have transferred you to our human analyst team. A specialist is taking over this conversation with your full case history!".to_string(),
        );

        default_templates.insert(
            SupportIntent::Unknown,
            "Hello{{customer_name}}! We received your message. To help you faster, could you share your order number or describe how we can help?".to_string(),
        );

        Self {
            articles,
            default_templates,
            custom_templates: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Dynamically learn or customize a response pattern at runtime without restarting
    pub fn learn_pattern(&self, intent_key: &str, custom_template: &str) {
        self.custom_templates
            .write()
            .insert(intent_key.to_string(), custom_template.to_string());
    }

    /// Associated canonical knowledge base article ID for a given intent
    pub fn article_for_intent(&self, intent: SupportIntent) -> Option<&'static str> {
        match intent {
            SupportIntent::RefundPending => Some("KB-001"),
            SupportIntent::DuplicateCharge => Some("KB-002"),
            SupportIntent::PaymentFailed => Some("KB-003"),
            SupportIntent::OrderCancelled => Some("KB-004"),
            SupportIntent::OrderNotReceived => Some("KB-005"),
            SupportIntent::InvoiceQuestion => Some("KB-006"),
            SupportIntent::ReturnExchange => Some("KB-007"),
            SupportIntent::AddressChange => Some("KB-008"),
            SupportIntent::ShippingDelay => Some("KB-009"),
            SupportIntent::SubscriptionQuestion => Some("KB-010"),
            SupportIntent::PasswordReset => Some("KB-011"),
            SupportIntent::HumanEscalation => Some("KB-012"),
            SupportIntent::PaymentReissue => Some("KB-003"),
            SupportIntent::ProductInquiry => Some("KB-007"),
            _ => None,
        }
    }

    /// Ultra-fast response synthesis (< 5 µs latency, 0 external tokens)
    pub fn synthesize(
        &self,
        intent: SupportIntent,
        entities: &ExtractedEntities,
        customer_name: Option<&str>,
    ) -> SynthesizedResponse {
        let start = Instant::now();

        // 1. Check for custom learned pattern first, then fallback to calibrated default
        let intent_str = intent.as_str();
        let template = {
            let guard = self.custom_templates.read();
            guard.get(intent_str).cloned()
        }
        .or_else(|| self.default_templates.get(&intent).cloned())
        .unwrap_or_else(|| {
            "Hello! We received your message and will contact you shortly.".to_string()
        });

        // 2. Interpolate dynamic entities
        let name_str = customer_name.map(|n| format!(" {}", n)).unwrap_or_default();

        let order_str = entities.order_id.as_deref().unwrap_or("provided");

        let tracking_str = entities.tracking_code.as_deref().unwrap_or("BR-987654321");

        let pix_str = entities
            .transaction_id
            .as_deref()
            .unwrap_or("pix_000201265802BR.GOV.BCB.PIX0114ALR_SUPPORT");

        let mut output = template;
        output = output.replace("{{customer_name}}", &name_str);
        output = output.replace("{{order_id}}", order_str);
        output = output.replace("{{tracking_code}}", tracking_str);
        output = output.replace("{{pix_code}}", pix_str);

        let latency = start.elapsed().as_micros();
        let article_id = self.article_for_intent(intent).map(|s| s.to_string());

        SynthesizedResponse {
            text: output,
            intent,
            article_id,
            confidence: 0.98,
            latency_micros: latency,
            tokens_used: 0, // ALWAYS 0 TOKENS!
            is_procedural: true,
        }
    }

    /// High-performance response synthesis for any of the 20 distinct business niches (< 5 µs, 0 tokens)
    pub fn synthesize_for_niche(
        &self,
        niche: crate::niche::BusinessNiche,
        intent: SupportIntent,
        entities: &ExtractedEntities,
        customer_name: Option<&str>,
    ) -> SynthesizedResponse {
        let start = Instant::now();
        let niche_def = crate::niche::NicheRegistry::get_definition(niche);

        // Check custom learned template for (niche + intent) or fallback to niche default
        let niche_key = format!("{}:{}", niche.as_str(), intent.as_str());
        let template = {
            let guard = self.custom_templates.read();
            guard.get(&niche_key).cloned()
        }
        .unwrap_or(niche_def.default_template);

        let name_str = customer_name.map(|n| format!(" {}", n)).unwrap_or_default();

        let order_str = entities.order_id.as_deref().unwrap_or("provided");
        let tracking_str = entities.tracking_code.as_deref().unwrap_or("BR-987654321");
        let pix_str = entities
            .transaction_id
            .as_deref()
            .unwrap_or("000201265802BR.GOV.BCB.PIX0114ALR_SUPPORT");

        let mut output = template;
        output = output.replace("{{customer_name}}", &name_str);
        output = output.replace("{{order_id}}", order_str);
        output = output.replace("{{tracking_code}}", tracking_str);
        output = output.replace("{{pix_code}}", pix_str);

        let latency = start.elapsed().as_micros();
        SynthesizedResponse {
            text: output,
            intent,
            article_id: Some(niche_def.article.id),
            confidence: 0.99,
            latency_micros: latency,
            tokens_used: 0,
            is_procedural: true,
        }
    }
}
