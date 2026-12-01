//! One coherent view of the knowledge the runtime may use (V8.7).
//!
//! The runtime legitimately keeps several knowledge representations:
//!
//! * validated `ALRKA1` artifacts (sparse classifier + verifier + calibration);
//! * governed compiled skills (per-domain `CompiledSkillStore`);
//! * caller-supplied dynamic criteria (`choice` / `noul` / `score`), which are
//!   evaluation material, not stored knowledge.
//!
//! They are not interchangeable: a prototype skill cannot be scored as a sparse
//! artifact, and a request-time description set is not a learned bank. This
//! module therefore does **not** merge them into one inference structure. It
//! exposes one *catalogue* with a stable descriptor per unit of knowledge and a
//! capability-aware dispatch order, so REST, MCP, CLI and native callers all see
//! the same active knowledge and the same answer to "which module should handle
//! this capability for this tenant and domain?".
//!
//! The catalogue is a read-only projection. It never promotes, revokes or
//! mutates anything, and it reads only the services' own snapshots, so it cannot
//! become a third knowledge registry.

use crate::artifacts::ArtifactService;
use crate::decision::DecisionRuntime;
use crate::knowledge::KnowledgeService;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;

/// What a descriptor describes. The value is part of the public wire shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnowledgeKind {
    /// A validated `ALRKA1` artifact bank.
    Artifact,
    /// A governed compiled skill active in a domain registry.
    CompiledSkill,
    /// A training-free dynamic evaluator (request-time criteria).
    Dynamic,
}

impl KnowledgeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Artifact => "artifact",
            Self::CompiledSkill => "compiled_skill",
            Self::Dynamic => "dynamic",
        }
    }
}

/// Stable descriptor for one unit of usable knowledge.
///
/// `identity` is unique per representation: an artifact and a compiled skill may
/// describe the same intent without being the same knowledge, and the runtime
/// must not silently treat one as the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeDescriptor {
    pub identity: String,
    pub kind: KnowledgeKind,
    pub tenant: String,
    pub domain: String,
    pub generation: u64,
    /// Capabilities this knowledge can answer, e.g. `["choice"]`.
    pub capabilities: Vec<String>,
    pub feature_schema: String,
    pub calibration: String,
    /// `active`, `validated`, `revoked` or `available`.
    pub lifecycle: String,
    /// Representation-specific metadata (digest, version, accuracy).
    #[serde(default)]
    pub metadata: Value,
}

impl KnowledgeDescriptor {
    pub fn supports(&self, capability: &str) -> bool {
        self.capabilities
            .iter()
            .any(|candidate| candidate == capability)
    }
}

/// Read-only catalogue over the existing services.
pub struct KnowledgeCatalog {
    artifacts: Arc<ArtifactService>,
    knowledge: Arc<KnowledgeService>,
    decision: Arc<DecisionRuntime>,
    tenant: String,
}

impl KnowledgeCatalog {
    pub fn new(
        artifacts: Arc<ArtifactService>,
        knowledge: Arc<KnowledgeService>,
        decision: Arc<DecisionRuntime>,
        tenant: String,
    ) -> Self {
        Self {
            artifacts,
            knowledge,
            decision,
            tenant,
        }
    }

    /// Every active, validated unit of knowledge, in dispatch priority order.
    pub fn descriptors(&self) -> Vec<KnowledgeDescriptor> {
        let calibration = self.decision.calibration_status().as_str().to_string();
        let artifact_status = self.artifacts.status();
        let mut out = Vec::new();

        if let Some(active) = artifact_status.get("active") {
            let active_art = self.artifacts.active_artifact();
            let choice_auth = self
                .artifacts
                .capability_authorization_state("choice", "default", "default");
            let noul_auth = self
                .artifacts
                .capability_authorization_state("noul", "default", "default");
            let score_auth = self
                .artifacts
                .capability_authorization_state("score", "default", "default");
            let has_sem_repr = active_art
                .as_ref()
                .is_some_and(|a| a.semantic_representation().is_some());
            let mut capabilities = vec!["artifact".to_string()];
            if choice_auth.authorized {
                capabilities.push("choice".to_string());
                capabilities.push("dynamic_choice".to_string());
            }
            if noul_auth.authorized {
                capabilities.push("noul".to_string());
                capabilities.push("semantic_noul".to_string());
            }
            if score_auth.authorized {
                capabilities.push("score".to_string());
                capabilities.push("semantic_score".to_string());
            }
            if has_sem_repr
                && (choice_auth.authorized || noul_auth.authorized || score_auth.authorized)
            {
                capabilities.push("semantic_representation".to_string());
            }
            let feature_schema = if has_sem_repr {
                "alrka1_semantic_alrsr1_v1"
            } else {
                "alrka1_sparse_v1"
            };
            let mut meta = active.clone();
            if let Some(obj) = meta.as_object_mut() {
                obj.insert(
                    "capability_states".to_string(),
                    json!({
                        "choice": choice_auth,
                        "noul": noul_auth,
                        "score": score_auth,
                    }),
                );
            }
            out.push(KnowledgeDescriptor {
                identity: format!(
                    "artifact:{}",
                    active
                        .get("artifact_id")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown")
                ),
                kind: KnowledgeKind::Artifact,
                tenant: self.tenant.clone(),
                domain: "default".to_string(),
                generation: active
                    .get("generation")
                    .and_then(Value::as_u64)
                    .or_else(|| artifact_status.get("generation").and_then(Value::as_u64))
                    .unwrap_or(0),
                capabilities,
                feature_schema: feature_schema.to_string(),
                calibration: calibration.clone(),
                lifecycle: "active".to_string(),
                metadata: meta,
            });
        }

        if let Ok(status) = self.knowledge.status(None) {
            if let Some(domains) = status.get("domains").and_then(Value::as_array) {
                for domain in domains {
                    let name = domain
                        .get("domain")
                        .and_then(Value::as_str)
                        .unwrap_or("general");
                    let generation = domain
                        .get("generation")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let Some(skills) = domain.get("skills").and_then(Value::as_array) else {
                        continue;
                    };
                    for skill in skills {
                        let skill_id = skill
                            .get("skill_id")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown");
                        let version = skill.get("version").and_then(Value::as_u64).unwrap_or(0);
                        out.push(KnowledgeDescriptor {
                            identity: format!("skill:{skill_id}@v{version}"),
                            kind: KnowledgeKind::CompiledSkill,
                            tenant: self.tenant.clone(),
                            domain: name.to_string(),
                            generation,
                            capabilities: vec!["choice".to_string()],
                            feature_schema: "compiled_skill_v1".to_string(),
                            calibration: calibration.clone(),
                            lifecycle: "active".to_string(),
                            metadata: skill.clone(),
                        });
                    }
                }
            }
        }

        // Training-free dynamic evaluators are always available and never stored
        // as knowledge. They are listed last: they only run when no validated
        // knowledge covers the capability.
        for (identity, capability) in [
            ("dynamic:choice", "choice"),
            ("dynamic:noul", "noul"),
            ("dynamic:score", "score"),
        ] {
            out.push(KnowledgeDescriptor {
                identity: identity.to_string(),
                kind: KnowledgeKind::Dynamic,
                tenant: self.tenant.clone(),
                domain: "*".to_string(),
                generation: 0,
                capabilities: vec![capability.to_string()],
                feature_schema: "request_time_criteria_v1".to_string(),
                calibration: "not_applicable".to_string(),
                lifecycle: "available".to_string(),
                metadata: json!({"stored": false}),
            });
        }
        out
    }

    /// First descriptor that can answer `capability` for `domain`, following the
    /// documented precedence: validated artifact, compiled skill, dynamic.
    pub fn select(&self, domain: Option<&str>, capability: &str) -> Option<KnowledgeDescriptor> {
        self.descriptors().into_iter().find(|descriptor| {
            descriptor.supports(capability)
                && domain
                    .map(|requested| descriptor.domain == requested || descriptor.domain == "*")
                    .unwrap_or(true)
        })
    }

    /// The operator-facing snapshot. Deliberately small and deterministic so two
    /// transports can be compared byte for byte.
    pub fn snapshot(&self) -> Value {
        let descriptors = self.descriptors();
        let mut identities = std::collections::BTreeSet::new();
        let mut duplicates = Vec::new();
        for descriptor in &descriptors {
            if !identities.insert(descriptor.identity.clone()) {
                duplicates.push(descriptor.identity.clone());
            }
        }
        json!({
            "tenant": self.tenant,
            "version": crate::SERVE_VERSION,
            "dispatch_order": ["artifact", "compiled_skill", "dynamic"],
            "capabilities": ["choice", "noul", "score"],
            "descriptors": descriptors,
            "count": descriptors.len(),
            "duplicate_identities": duplicates,
            "cache": self.decision.cache_stats(),
            "calibration": self.decision.calibration_status().as_str(),
            "action_authorized": false,
        })
    }
}
