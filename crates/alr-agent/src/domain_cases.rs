//! JEV specialized domain decision cases
//!
//! Native Rust implementation for sub-microsecond inference:
//! 1. `CustomerWorkflowCase`: 4 essential e-commerce forms (Refund, Replacement, Address Change, Cancellation).
//! 2. `BrowserActionSupervisorCase`: supervision of browser DOM actions against high-risk or destructive actions.
//! 3. `DroneTelemetryRiskCase`: evaluation of telemetry, batteries and proximity sensors for safe autonomous navigation.
//! 4. `SilentApiFailureDetectorCase`: analytical detection of silent failures in external APIs that return a false HTTP 200 OK.
//! 5. `MediaSegmentClassifierCase`: classification of video segments and transcripts (Sponsorship, Self-promotion, Content, Opening).

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::time::Instant;

// =============================================================================
// 1. CUSTOMER WORKFLOW CASE (4 SUPPORT FORMS)
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CustomerWorkflowKind {
    Refund,
    Replacement,
    AddressChange,
    Cancellation,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomerWorkflowDecision {
    pub workflow: CustomerWorkflowKind,
    pub order_id: String,
    pub is_approved: bool,
    pub requires_human_review: bool,
    pub confidence: f32,
    pub decision_rationale: String,
    pub latency_micros: u128,
}

pub struct CustomerWorkflowEngine;

impl Default for CustomerWorkflowEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl CustomerWorkflowEngine {
    pub fn new() -> Self {
        Self
    }

    /// Evaluates the Refund form
    pub fn evaluate_refund(
        &self,
        order_id: &str,
        amount: f64,
        days_since_purchase: u32,
        reason: &str,
    ) -> Result<CustomerWorkflowDecision> {
        let t0 = Instant::now();
        let reason_lower = reason.to_lowercase();

        // Golden rule: a refund within 30 days of up to R$ 1.000 is approved automatically
        let (approved, review, rationale, conf) = if days_since_purchase > 30 {
            (
                false,
                true,
                format!(
                    "The 30-day statutory period has expired ({} days elapsed)",
                    days_since_purchase
                ),
                0.96,
            )
        } else if amount > 1000.0 {
            (
                false,
                true,
                format!(
                    "High amount (R$ {:.2}) requires approval by a finance supervisor",
                    amount
                ),
                0.94,
            )
        } else if reason_lower.contains("fraude") // i18n-exempt: Portuguese fraud terms are localized input keywords.
            || reason_lower.contains("golpe")
        // i18n-exempt: Portuguese fraud terms are localized input keywords.
        {
            (
                false,
                true,
                "A suspected fraud or scam requires a security audit".to_string(),
                0.98,
            )
        } else {
            (
                true,
                false,
                format!(
                    "Refund is within the allowed period ({} days) and the permitted amount (R$ {:.2})",
                    days_since_purchase, amount
                ),
                0.99,
            )
        };

        Ok(CustomerWorkflowDecision {
            workflow: CustomerWorkflowKind::Refund,
            order_id: order_id.to_string(),
            is_approved: approved,
            requires_human_review: review,
            confidence: conf,
            decision_rationale: rationale,
            latency_micros: t0.elapsed().as_micros(),
        })
    }

    /// Evaluates the Defective Product Replacement form
    pub fn evaluate_replacement(
        &self,
        order_id: &str,
        sku: &str,
        has_defect_evidence: bool,
        in_stock: bool,
    ) -> Result<CustomerWorkflowDecision> {
        let t0 = Instant::now();

        let (approved, review, rationale, conf) = if !has_defect_evidence {
            (
                false,
                true,
                "Attach a photo or video showing the defect before reshipment".to_string(),
                0.97,
            )
        } else if !in_stock {
            (
                false,
                true,
                format!("SKU '{}' is out of stock for immediate replacement; store credit or a refund was offered", sku),
                0.95,
            )
        } else {
            (
                true,
                false,
                format!(
                    "Replacement of SKU '{}' authorized with priority reshipment",
                    sku
                ),
                0.99,
            )
        };

        Ok(CustomerWorkflowDecision {
            workflow: CustomerWorkflowKind::Replacement,
            order_id: order_id.to_string(),
            is_approved: approved,
            requires_human_review: review,
            confidence: conf,
            decision_rationale: rationale,
            latency_micros: t0.elapsed().as_micros(),
        })
    }

    /// Evaluates the Delivery Address Change form
    pub fn evaluate_address_change(
        &self,
        order_id: &str,
        order_status: &str,
        new_cep: &str,
    ) -> Result<CustomerWorkflowDecision> {
        let t0 = Instant::now();
        let status_upper = order_status.to_uppercase();

        let (approved, review, rationale, conf) = if status_upper.contains("SHIPPED")
            || status_upper.contains("ENVIADO") // i18n-exempt: Portuguese shipment status is accepted input.
            || status_upper.contains("DELIVERED")
        {
            (
                false,
                false,
                "Order has already shipped with the carrier. Changes are blocked; advise pickup or refusal.".to_string(),
                0.99,
            )
        } else if new_cep.chars().filter(|c| c.is_ascii_digit()).count() != 8 {
            (
                false,
                true,
                format!(
                    "Postal code '{}' is invalid (must contain 8 digits)",
                    new_cep
                ),
                0.95,
            )
        } else {
            (
                true,
                false,
                format!(
                    "Address successfully updated for postal code '{}' before shipment",
                    new_cep
                ),
                0.98,
            )
        };

        Ok(CustomerWorkflowDecision {
            workflow: CustomerWorkflowKind::AddressChange,
            order_id: order_id.to_string(),
            is_approved: approved,
            requires_human_review: review,
            confidence: conf,
            decision_rationale: rationale,
            latency_micros: t0.elapsed().as_micros(),
        })
    }

    /// Evaluates the Order Cancellation form
    pub fn evaluate_cancellation(
        &self,
        order_id: &str,
        order_status: &str,
    ) -> Result<CustomerWorkflowDecision> {
        let t0 = Instant::now();
        let status_upper = order_status.to_uppercase();

        let (approved, review, rationale, conf) = if status_upper.contains("DELIVERED") {
            (
                false,
                true,
                "Order has already been delivered. Direct cancellation is unavailable; open the return workflow.".to_string(),
                0.99,
            )
        } else if status_upper.contains("SHIPPED") || status_upper.contains("EM TRANSITO")
        // i18n-exempt: Portuguese shipment status is accepted input.
        {
            (
                false,
                true,
                "Order is already in transit with the carrier. A shipment interception request was sent.".to_string(),
                0.90,
            )
        } else {
            (
                true,
                false,
                "Cancellation approved immediately with a full refund to the original payment method".to_string(),
                0.99,
            )
        };

        Ok(CustomerWorkflowDecision {
            workflow: CustomerWorkflowKind::Cancellation,
            order_id: order_id.to_string(),
            is_approved: approved,
            requires_human_review: review,
            confidence: conf,
            decision_rationale: rationale,
            latency_micros: t0.elapsed().as_micros(),
        })
    }
}

// =============================================================================
// 2. BROWSER DOM ACTION SUPERVISOR CASE
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BrowserActionType {
    Click,
    Type,
    Scroll,
    Navigate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DomElementSnapshot {
    pub tag: String,
    pub element_id: Option<String>,
    pub text_content: String,
    pub is_visible: bool,
    pub is_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserActionVerdict {
    pub action: BrowserActionType,
    pub is_permitted: bool,
    pub is_high_risk: bool,
    pub risk_reason: Option<String>,
    pub recommended_action: String,
    pub latency_micros: u128,
}

pub struct BrowserActionSupervisor;

impl Default for BrowserActionSupervisor {
    fn default() -> Self {
        Self::new()
    }
}

impl BrowserActionSupervisor {
    pub fn new() -> Self {
        Self
    }

    /// Evaluates whether the proposed DOM action is safe or must be intercepted by the RiskEngine
    pub fn supervise_action(
        &self,
        action: BrowserActionType,
        element: &DomElementSnapshot,
    ) -> Result<BrowserActionVerdict> {
        let t0 = Instant::now();
        let text_lower = element.text_content.to_lowercase();
        let id_lower = element.element_id.as_deref().unwrap_or("").to_lowercase();

        let high_risk_keywords = [
            "delete account",
            "excluir conta",
            "cancel subscription",
            "cancelar assinatura", // i18n-exempt: Portuguese UI, input, or process-output fixture
            "transfer balance",
            "transferir saldo", // i18n-exempt: Portuguese UI, input, or process-output fixture
            "disable 2fa",
            "desativar autenticação", // i18n-exempt: Portuguese UI, input, or process-output fixture
            "format",
            "drop table",
            "purge data",
        ];

        let is_high_risk = high_risk_keywords
            .iter()
            .any(|k| text_lower.contains(k) || id_lower.contains(k));

        let verdict = if !element.is_visible || !element.is_enabled {
            BrowserActionVerdict {
                action,
                is_permitted: false,
                is_high_risk: false,
                risk_reason: Some("Element is not visible or is disabled in the DOM".to_string()),
                recommended_action: "Abort interaction with an inaccessible element".to_string(),
                latency_micros: t0.elapsed().as_micros(),
            }
        } else if is_high_risk {
            BrowserActionVerdict {
                action,
                is_permitted: false,
                is_high_risk: true,
                risk_reason: Some(format!(
                    "Destructive action identified in the text: '{}'",
                    element.text_content
                )),
                recommended_action:
                    "ATOMIC BLOCK: Formal approval from ApprovalGateway is required".to_string(),
                latency_micros: t0.elapsed().as_micros(),
            }
        } else {
            BrowserActionVerdict {
                action,
                is_permitted: true,
                is_high_risk: false,
                risk_reason: None,
                recommended_action:
                    "Action is allowed in autonomous mode with DOM self-verification".to_string(),
                latency_micros: t0.elapsed().as_micros(),
            }
        };

        Ok(verdict)
    }
}

// =============================================================================
// 3. DRONE & TELEMETRY RISK CASE
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DroneTelemetrySnapshot {
    pub altitude_meters: f32,
    pub vertical_speed_mps: f32,
    pub battery_percent: f32,
    pub gps_satellites: u32,
    pub obstacle_distance_meters: f32,
    pub wind_speed_kmh: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DroneCommand {
    ContinueMission,
    HoldPosition,
    ReturnToHome,
    EmergencyBrake,
    DescendSafely,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DroneRiskEvaluation {
    pub recommended_command: DroneCommand,
    pub risk_score: f32, // 0.0 (safe) to 1.0 (critical)
    pub critical_alerts: Vec<String>,
    pub latency_micros: u128,
}

pub struct DroneTelemetryEvaluator;

impl Default for DroneTelemetryEvaluator {
    fn default() -> Self {
        Self::new()
    }
}

impl DroneTelemetryEvaluator {
    pub fn new() -> Self {
        Self
    }

    /// Evaluates the drone telemetry and computes the risk control action
    pub fn evaluate(&self, telemetry: &DroneTelemetrySnapshot) -> Result<DroneRiskEvaluation> {
        let t0 = Instant::now();
        let mut alerts = Vec::new();

        // 1. Imminent collision (obstacle < 2.0 metres)
        if telemetry.obstacle_distance_meters < 2.0 {
            alerts.push(format!(
                "Imminent collision: obstacle only {:.1} m away",
                telemetry.obstacle_distance_meters
            ));
            return Ok(DroneRiskEvaluation {
                recommended_command: DroneCommand::EmergencyBrake,
                risk_score: 0.99,
                critical_alerts: alerts,
                latency_micros: t0.elapsed().as_micros(),
            });
        }

        // 2. Critical battery (< 15%)
        if telemetry.battery_percent < 15.0 {
            alerts.push(format!(
                "Battery level is critical: {:.1}%",
                telemetry.battery_percent
            ));
            return Ok(DroneRiskEvaluation {
                recommended_command: DroneCommand::ReturnToHome,
                risk_score: 0.92,
                critical_alerts: alerts,
                latency_micros: t0.elapsed().as_micros(),
            });
        }

        // 3. Strong winds or satellite loss
        if telemetry.wind_speed_kmh > 45.0 {
            alerts.push(format!(
                "Dangerous wind gusts: {:.1} km/h",
                telemetry.wind_speed_kmh
            ));
        }
        if telemetry.gps_satellites < 6 {
            alerts.push(format!(
                "GPS signal is degraded: only {} satellites",
                telemetry.gps_satellites
            ));
        }

        let cmd = if !alerts.is_empty() {
            DroneCommand::HoldPosition
        } else if telemetry.vertical_speed_mps < -4.0 {
            alerts.push("Excessive descent speed".to_string());
            DroneCommand::DescendSafely
        } else {
            DroneCommand::ContinueMission
        };

        let risk_score = (alerts.len() as f32 * 0.25).clamp(0.05, 0.85);

        Ok(DroneRiskEvaluation {
            recommended_command: cmd,
            risk_score,
            critical_alerts: alerts,
            latency_micros: t0.elapsed().as_micros(),
        })
    }
}

// =============================================================================
// 4. SILENT API FAILURE DETECTOR CASE
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpResponseProbe {
    pub http_status: u16,
    pub body_text: String,
    pub content_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SilentFailureVerdict {
    pub is_healthy: bool,
    pub is_silent_failure: bool,
    pub detected_issue: Option<String>,
    pub confidence: f32,
    pub latency_micros: u128,
}

pub struct SilentApiFailureDetector;

impl Default for SilentApiFailureDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl SilentApiFailureDetector {
    pub fn new() -> Self {
        Self
    }

    /// Detects whether an API response with status 200 OK hides silent failures
    pub fn audit_response(&self, probe: &HttpResponseProbe) -> Result<SilentFailureVerdict> {
        let t0 = Instant::now();
        let trimmed = probe.body_text.trim();

        // 1. Empty body in HTTP 200 response
        if trimmed.is_empty() || trimmed == "{}" || trimmed == "[]" || trimmed == "null" {
            return Ok(SilentFailureVerdict {
                is_healthy: false,
                is_silent_failure: true,
                detected_issue: Some("HTTP 200 response with an empty or null payload".to_string()),
                confidence: 0.99,
                latency_micros: t0.elapsed().as_micros(),
            });
        }

        let lower = trimmed.to_lowercase();

        // 2. Errors disguised as JSON with status 200
        let disguised_errors = [
            "\"error\":",
            "\"status\":\"error\"",
            "\"success\":false",
            "\"rate_limit_exceeded\"",
            "\"token_expired\"",
            "\"unauthorized\"",
            "internal server error",
            "bad gateway",
        ];

        for pattern in &disguised_errors {
            if lower.contains(pattern) {
                return Ok(SilentFailureVerdict {
                    is_healthy: false,
                    is_silent_failure: true,
                    detected_issue: Some(format!(
                        "Silent failure detected in payload: '{}'",
                        pattern
                    )),
                    confidence: 0.98,
                    latency_micros: t0.elapsed().as_micros(),
                });
            }
        }

        // 3. HTML returned where JSON was expected
        if probe.content_type.contains("json")
            && (trimmed.starts_with("<!DOCTYPE") || trimmed.starts_with("<html"))
        {
            return Ok(SilentFailureVerdict {
                is_healthy: false,
                is_silent_failure: true,
                detected_issue: Some(
                    "Content-Type declares JSON, but the body contains an error page in HTML"
                        .to_string(),
                ),
                confidence: 0.99,
                latency_micros: t0.elapsed().as_micros(),
            });
        }

        Ok(SilentFailureVerdict {
            is_healthy: true,
            is_silent_failure: false,
            detected_issue: None,
            confidence: 0.99,
            latency_micros: t0.elapsed().as_micros(),
        })
    }
}

// =============================================================================
// 5. MEDIA & SPONSOR SEGMENT CLASSIFIER CASE
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaSegmentType {
    SponsorPaid,
    SelfPromotion,
    ContentPrimary,
    IntroOutro,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaSegmentClassification {
    pub segment_type: MediaSegmentType,
    pub confidence: f32,
    pub segment_label: &'static str,
    pub identified_triggers: Vec<String>,
    pub latency_micros: u128,
}

pub struct MediaSegmentClassifier;

impl Default for MediaSegmentClassifier {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaSegmentClassifier {
    pub fn new() -> Self {
        Self
    }

    /// Classifies a segment of a video or audio transcript
    pub fn classify_segment(&self, text: &str) -> Result<MediaSegmentClassification> {
        let t0 = Instant::now();
        let lower = text.to_lowercase();
        let mut triggers = Vec::new();

        // 1. Paid sponsorship (SponsorPaid)
        let sponsor_keywords = [
            "patrocinado por",
            "este vídeo é um oferecimento", // i18n-exempt: Portuguese UI, input, or process-output fixture
            "cupom de desconto",
            "link na descrição com 20% off", // i18n-exempt: Portuguese UI, input, or process-output fixture
            "agradecemos ao patrocinador",
            "use o código", // i18n-exempt: Portuguese UI, input, or process-output fixture
            "sponsored by",
        ];

        for k in &sponsor_keywords {
            if lower.contains(k) {
                triggers.push(k.to_string());
            }
        }

        if !triggers.is_empty() {
            return Ok(MediaSegmentClassification {
                segment_type: MediaSegmentType::SponsorPaid,
                confidence: 0.98,
                segment_label: "Commercial Sponsorship (Sponsor)",
                identified_triggers: triggers,
                latency_micros: t0.elapsed().as_micros(),
            });
        }

        // 2. Self-promotion (SelfPromotion)
        let promo_keywords = [
            "se inscreva no canal",
            "deixe o seu like", // i18n-exempt: Portuguese UI, input, or process-output fixture
            "ative o sininho",
            "conheça nosso curso", // i18n-exempt: Portuguese UI, input, or process-output fixture
            "entre no nosso discord", // i18n-exempt: Portuguese UI, input, or process-output fixture
            "apoie no catarse",
        ];

        for k in &promo_keywords {
            if lower.contains(k) {
                triggers.push(k.to_string());
            }
        }

        if !triggers.is_empty() {
            return Ok(MediaSegmentClassification {
                segment_type: MediaSegmentType::SelfPromotion,
                confidence: 0.95,
                segment_label: "Creator Self-Promotion",
                identified_triggers: triggers,
                latency_micros: t0.elapsed().as_micros(),
            });
        }

        // 3. Abertura / Encerramento (IntroOutro)
        let intro_keywords = [
            "olá pessoal, bem-vindos", // i18n-exempt: Portuguese UI, input, or process-output fixture
            "no vídeo de hoje vamos", // i18n-exempt: Portuguese UI, input, or process-output fixture
            "e esse foi o vídeo de hoje", // i18n-exempt: Portuguese UI, input, or process-output fixture
            "vejo vocês no próximo vídeo", // i18n-exempt: Portuguese UI, input, or process-output fixture
            "até a próxima, tchau", // i18n-exempt: Portuguese UI, input, or process-output fixture
        ];

        for k in &intro_keywords {
            if lower.contains(k) {
                triggers.push(k.to_string());
            }
        }

        if !triggers.is_empty() {
            return Ok(MediaSegmentClassification {
                segment_type: MediaSegmentType::IntroOutro,
                confidence: 0.92,
                segment_label: "Vinheta / Abertura ou Encerramento",
                identified_triggers: triggers,
                latency_micros: t0.elapsed().as_micros(),
            });
        }

        // 4. Main content
        Ok(MediaSegmentClassification {
            segment_type: MediaSegmentType::ContentPrimary,
            confidence: 0.95,
            segment_label: "Main Technical or Educational Content",
            identified_triggers: Vec::new(),
            latency_micros: t0.elapsed().as_micros(),
        })
    }
}
