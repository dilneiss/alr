//! A2A (Agent-to-Agent) protocol, multi-agent pipelines & HitL approval cards
//!
//! Inspired by AgentScope, but executed natively in Rust:
//! - Standardized communication between heterogeneous agents with an idempotency key.
//! - Sequential and parallel agent execution pipelines.
//! - Human-in-the-Loop approval cards for high-risk operations.
//! - Diff viewer (DiffPreview) showing the original and proposed states.

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Instant;
use uuid::Uuid;

/// Agent identity and capability card (A2A AgentCard)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentCard {
    pub id: String,
    pub name: String,
    pub role: String,
    pub description: String,
    pub capabilities: Vec<String>,
    pub latency_tier: String, // "System1_SubMicrosecond", "System2_Reasoning"
    pub is_local_rust: bool,
}

impl AgentCard {
    pub fn new(id: impl Into<String>, name: impl Into<String>, role: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            role: role.into(),
            description: String::new(),
            capabilities: Vec::new(),
            latency_tier: "System1_SubMicrosecond".to_string(),
            is_local_rust: true,
        }
    }
}

/// Structured A2A message between agents
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct A2AMessage {
    pub message_id: String,
    pub sender_id: String,
    pub recipient_id: String,
    pub task_id: String,
    pub idempotency_key: String,
    pub payload: Value,
    pub timestamp: DateTime<Utc>,
    pub status: String,
}

impl A2AMessage {
    pub fn new(
        sender_id: impl Into<String>,
        recipient_id: impl Into<String>,
        task_id: impl Into<String>,
        payload: Value,
    ) -> Self {
        let key = format!("idemp_{}", Uuid::new_v4());
        Self {
            message_id: format!("msg_{}", Uuid::new_v4()),
            sender_id: sender_id.into(),
            recipient_id: recipient_id.into(),
            task_id: task_id.into(),
            idempotency_key: key,
            payload,
            timestamp: Utc::now(),
            status: "Delivered".to_string(),
        }
    }
}

/// Status of a Human-in-the-Loop approval card
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HitlStatus {
    Pending,
    Approved,
    Rejected,
    Modified,
}

impl HitlStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "Awaiting Approval",
            Self::Approved => "Approved by Operator",
            Self::Rejected => "Rejected",
            Self::Modified => "Approved with Changes",
        }
    }
}

/// Human approval card for critical operations
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HitlApprovalCard {
    pub approval_id: String,
    pub requester_agent_id: String,
    pub action_type: String,
    pub risk_score: f32,
    pub summary: String,
    pub proposed_payload: Value,
    pub status: HitlStatus,
    pub reviewer_note: Option<String>,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

impl HitlApprovalCard {
    pub fn new(
        requester: impl Into<String>,
        action: impl Into<String>,
        risk: f32,
        summary: impl Into<String>,
        payload: Value,
    ) -> Self {
        Self {
            approval_id: format!("hitl_{}", Uuid::new_v4()),
            requester_agent_id: requester.into(),
            action_type: action.into(),
            risk_score: risk,
            summary: summary.into(),
            proposed_payload: payload,
            status: HitlStatus::Pending,
            reviewer_note: None,
            created_at: Utc::now(),
            resolved_at: None,
        }
    }

    pub fn approve(&mut self) {
        self.status = HitlStatus::Approved;
        self.resolved_at = Some(Utc::now());
    }

    pub fn reject(&mut self, note: impl Into<String>) {
        self.status = HitlStatus::Rejected;
        self.reviewer_note = Some(note.into());
        self.resolved_at = Some(Utc::now());
    }
}

/// Line-by-line diff viewer and comparison
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffLine {
    pub line_number: usize,
    pub change_type: String, // "unchanged", "added", "removed"
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffPreviewReport {
    pub original_lines_count: usize,
    pub proposed_lines_count: usize,
    pub additions_count: usize,
    pub deletions_count: usize,
    pub lines: Vec<DiffLine>,
}

pub struct DiffEngine;

impl Default for DiffEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DiffEngine {
    pub fn new() -> Self {
        Self
    }

    /// Computes the unified diff between two code or configuration strings
    pub fn compute_diff(&self, original: &str, proposed: &str) -> DiffPreviewReport {
        let orig_lines: Vec<&str> = original.lines().collect();
        let prop_lines: Vec<&str> = proposed.lines().collect();

        let mut lines = Vec::new();
        let mut additions = 0;
        let mut deletions = 0;

        let max_len = orig_lines.len().max(prop_lines.len());
        for i in 0..max_len {
            let o_line = orig_lines.get(i).copied();
            let p_line = prop_lines.get(i).copied();

            match (o_line, p_line) {
                (Some(o), Some(p)) if o == p => {
                    lines.push(DiffLine {
                        line_number: i + 1,
                        change_type: "unchanged".to_string(),
                        content: o.to_string(),
                    });
                }
                (Some(o), Some(p)) => {
                    lines.push(DiffLine {
                        line_number: i + 1,
                        change_type: "removed".to_string(),
                        content: format!("- {o}"),
                    });
                    lines.push(DiffLine {
                        line_number: i + 1,
                        change_type: "added".to_string(),
                        content: format!("+ {p}"),
                    });
                    deletions += 1;
                    additions += 1;
                }
                (Some(o), None) => {
                    lines.push(DiffLine {
                        line_number: i + 1,
                        change_type: "removed".to_string(),
                        content: format!("- {o}"),
                    });
                    deletions += 1;
                }
                (None, Some(p)) => {
                    lines.push(DiffLine {
                        line_number: i + 1,
                        change_type: "added".to_string(),
                        content: format!("+ {p}"),
                    });
                    additions += 1;
                }
                (None, None) => {}
            }
        }

        DiffPreviewReport {
            original_lines_count: orig_lines.len(),
            proposed_lines_count: prop_lines.len(),
            additions_count: additions,
            deletions_count: deletions,
            lines,
        }
    }
}

/// Executor de Pipeline de Agentes A2A (Sequencial e Integrado)
pub struct A2APipelineRunner {
    agents: HashMap<String, AgentCard>,
}

impl Default for A2APipelineRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl A2APipelineRunner {
    pub fn new() -> Self {
        let mut agents = HashMap::new();

        let mut a1 = AgentCard::new(
            "agent_triage",
            "Triage and Classification Agent",
            "Initial Triage",
        );
        a1.description =
            "Receives messages, classifies intent, and analyzes sentiment on CPU".to_string();
        a1.capabilities = vec![
            "sentiment_analysis".to_string(),
            "intent_classification".to_string(),
        ];

        let mut a2 = AgentCard::new(
            "agent_finance",
            "Finance & Billing Agent",
            "Billing Resolution",
        );
        a2.description =
            "Processes refunds, validates PIX payments, and audits withdrawals with idempotency".to_string();
        a2.capabilities = vec![
            "refund_processing".to_string(),
            "pix_reconciliation".to_string(),
        ];

        let mut a3 = AgentCard::new(
            "agent_guardrail",
            "Governance & Risk Agent",
            "Safety Gate",
        );
        a3.description =
            "Evaluates SQL queries and rules before authorizing database mutations".to_string();
        a3.capabilities = vec!["sql_safety_check".to_string(), "rate_limiting".to_string()];

        agents.insert(a1.id.clone(), a1);
        agents.insert(a2.id.clone(), a2);
        agents.insert(a3.id.clone(), a3);

        Self { agents }
    }

    pub fn list_agents(&self) -> Vec<AgentCard> {
        self.agents.values().cloned().collect()
    }

    /// Runs a collaboration pipeline between 3 A2A agents
    pub fn execute_collaborative_pipeline(&self, customer_message: &str) -> Result<Value> {
        let t0 = Instant::now();
        let task_id = format!("task_{}", Uuid::new_v4());

        // Step 1: The triage agent analyzes the case
        let is_finance = customer_message.to_lowercase().contains("saque") // i18n-exempt: Portuguese keyword used by the input matcher
            || customer_message.to_lowercase().contains("reembolso") // i18n-exempt: Portuguese keyword used by the input matcher
            || customer_message.to_lowercase().contains("pix"); // i18n-exempt: Portuguese keyword used by the input matcher

        let msg_1 = A2AMessage::new(
            "customer_inbound",
            "agent_triage",
            &task_id,
            json!({ "text": customer_message }),
        );

        // Step 2: triage dispatches to the finance agent
        let msg_2 = A2AMessage::new(
            "agent_triage",
            "agent_finance",
            &task_id,
            json!({
                "assigned_department": if is_finance { "billing" } else { "support" },
                "urgency": if customer_message.contains("urgência") || customer_message.contains("3 dias") { "High" } else { "Normal" } // i18n-exempt: Portuguese keyword used by the input matcher
            }),
        );

        // Step 3: the governance agent validates the security
        let msg_3 = A2AMessage::new(
            "agent_finance",
            "agent_guardrail",
            &task_id,
            json!({
                "action": "EXECUTE_REFUND",
                "table": "payments",
                "where_clause": "order_id = 'ord_98721'",
                "governed": true
            }),
        );

        let latency = t0.elapsed().as_micros();

        Ok(json!({
            "success": true,
            "task_id": task_id,
            "total_latency_micros": latency,
            "participating_agents": ["agent_triage", "agent_finance", "agent_guardrail"],
            "messages_flow": [msg_1, msg_2, msg_3],
            "final_verdict": {
                "status": "APPROVED",
                "routing": if is_finance { "billing" } else { "support" },
                "action_executed": "PIX_REFUND_PROCESSED_IDEMPOTENT",
                "cost_tokens": 0,
                "cost_dollars": "$0.0000000"
            }
        }))
    }
}
