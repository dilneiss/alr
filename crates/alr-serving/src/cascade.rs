//! Adaptive semantic cascade, production path.
//!
//! ```text
//! T0 verified cache
//! T1 deterministic structural evidence
//! T2 learned sparse knowledge (active ALRKA1)
//! T3 compact candidate-conditioned verifier (inside the artifact)
//! T4 optional quantized/compact transformer (feature `semantic`)
//! T5 teacher (not configured; recorded as unavailable)
//! T6 explicit abstention
//! ```
//!
//! The cascade is one implementation shared by REST (`/v1/cascade/decide`) and
//! MCP (`alr.cascade.decide`). It is not a benchmark-only path: `AppState` builds
//! it once, and every tier reports its outcome so an avoidance number can be
//! traced back to the requests that produced it.
//!
//! Rules:
//! * A tier never turns an unverified input into an accepted decision. T3 can
//!   only veto; T4 can only *confirm* the artifact's top intent, never introduce
//!   a new class.
//! * A failed or disabled semantic tier abstains. It does not fall through to an
//!   unguarded argmax.
//! * A cache entry is keyed by artifact id, digest and generation, so a
//!   replacement or revocation cannot serve a stale verified decision.

use crate::artifacts::{ArtifactError, ArtifactService, RaceBoundary};
use crate::decision::DecisionRuntime;
use crate::learning::LearningService;
use alr_models::intent_representation::fold_text;
use alr_models::knowledge_artifact::{sha256_hex, ArtifactDecision, KnowledgeArtifact};
use alr_models::open_world::{inspect_structural_guard, StructuralStatus};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

const CACHE_CAPACITY: usize = 4096;

#[derive(Debug, Clone)]
struct CachedDecision {
    intent: String,
    confidence: f64,
}

#[derive(Default)]
struct Counters {
    total: AtomicU64,
    resolved: AtomicU64,
    abstained: AtomicU64,
    t0: AtomicU64,
    t1: AtomicU64,
    t2: AtomicU64,
    t3: AtomicU64,
    t4: AtomicU64,
    t5: AtomicU64,
    t6: AtomicU64,
}

pub struct CascadeService {
    artifacts: Arc<ArtifactService>,
    /// Kept so the cascade is constructed beside the canonical engine, not as a
    /// detached service. The canonical Choice/Noul/Score paths are unchanged.
    #[allow(dead_code)]
    decision: Arc<DecisionRuntime>,
    tenant: String,
    enabled: bool,
    confident_prob: f64,
    cache: Arc<Mutex<HashMap<String, CachedDecision>>>,
    counters: Counters,
    /// Optional T5 teacher + learning path. Absent in the minimal build unless an
    /// operator enables supervised learning; the cascade then abstains exactly as
    /// it did in V8.4.
    learning: Option<Arc<LearningService>>,
    domain: String,
}

impl CascadeService {
    pub fn new(
        artifacts: Arc<ArtifactService>,
        decision: Arc<DecisionRuntime>,
        tenant: String,
        enabled: bool,
        confident_prob: f64,
    ) -> Self {
        let cache = Arc::new(Mutex::new(HashMap::new()));
        let cache_for_hook = cache.clone();
        artifacts.register_cache_invalidator(Arc::new(move || {
            cache_for_hook.lock().clear();
        }));
        Self {
            artifacts,
            decision,
            tenant,
            enabled,
            confident_prob,
            cache,
            counters: Counters::default(),
            learning: None,
            domain: "default".to_string(),
        }
    }

    /// Attach the governed learning service. Teacher consultation is bounded by
    /// the teacher budget and only records candidate knowledge: T5 never accepts.
    pub fn with_learning(mut self, learning: Arc<LearningService>, domain: String) -> Self {
        self.learning = Some(learning);
        self.domain = domain;
        self
    }

    fn cache_key(text: &str, identity: &(String, String, u64)) -> String {
        sha256_hex(
            format!(
                "{}:{}:{}:{}",
                identity.0,
                identity.1,
                identity.2,
                fold_text(text)
            )
            .as_bytes(),
        )
    }

    fn record(&self, tier: &str) {
        self.counters.total.fetch_add(1, Ordering::Relaxed);
        match tier {
            "t0_verified_cache" => self.counters.t0.fetch_add(1, Ordering::Relaxed),
            "t1_structural" => self.counters.t1.fetch_add(1, Ordering::Relaxed),
            "t2_sparse_knowledge" => self.counters.t2.fetch_add(1, Ordering::Relaxed),
            "t3_compact_verifier" => self.counters.t3.fetch_add(1, Ordering::Relaxed),
            "t4_semantic_encoder" => self.counters.t4.fetch_add(1, Ordering::Relaxed),
            "t5_teacher" => self.counters.t5.fetch_add(1, Ordering::Relaxed),
            _ => self.counters.t6.fetch_add(1, Ordering::Relaxed),
        };
    }

    pub fn decide(&self, text: &str) -> Value {
        match self.decide_checked(text, false) {
            Ok(v) => v,
            Err(err) => json!({
                "tenant": self.tenant,
                "accepted": false,
                "abstained": true,
                "tier": "quarantined",
                "reason": err.to_string(),
                "action_authorized": false,
            }),
        }
    }

    pub fn decide_checked(&self, text: &str, strong: bool) -> Result<Value, ArtifactError> {
        if self.artifacts.is_quarantined() {
            return Err(ArtifactError::Quarantined(format!(
                "runtime is quarantined awaiting Admin restore reconciliation: {}",
                self.artifacts.revocation().quarantine_reasons().join("; ")
            )));
        }
        self.artifacts.fire_hook(RaceBoundary::BeforeSnapshot);
        let snap = self.artifacts.active_snapshot();
        if snap.is_some() {
            self.artifacts.fire_hook(RaceBoundary::AfterSnapshot);
        }
        let identity = snap
            .as_ref()
            .map(|s| (s.artifact_id.clone(), s.sha256.clone(), s.generation));
        let artifact = snap.as_ref().map(|s| s.artifact.clone());
        let mut resp = self.decide_with_snapshot(text, identity.clone(), artifact);
        if strong {
            if let Some((ref id, ref sha, gen)) = identity {
                self.artifacts.fire_hook(RaceBoundary::BeforeValidation);
                if self.artifacts.is_quarantined() {
                    return Err(ArtifactError::Quarantined(
                        "runtime entered quarantine before cascade commit".to_string(),
                    ));
                }
                if !self.artifacts.is_snapshot_current(id, sha, gen) {
                    return Err(ArtifactError::Conflict(format!(
                        "active knowledge generation `{gen}` changed before cascade response commit; retry against new generation"
                    )));
                }
                self.artifacts
                    .fire_hook(RaceBoundary::AfterValidationBeforeCommit);
            }
        }
        if let Some(obj) = resp.as_object_mut() {
            obj.insert(
                "consistency".to_string(),
                json!(if strong { "strong" } else { "snapshot" }),
            );
        }
        Ok(resp)
    }

    fn decide_with_snapshot(
        &self,
        text: &str,
        identity: Option<(String, String, u64)>,
        artifact: Option<Arc<KnowledgeArtifact>>,
    ) -> Value {
        let started = Instant::now();
        let text = text.trim();

        // T0 — verified cache.
        if let Some(identity) = &identity {
            let key = Self::cache_key(text, identity);
            if let Some(hit) = self.cache.lock().get(&key).cloned() {
                self.counters.total.fetch_add(1, Ordering::Relaxed);
                self.counters.resolved.fetch_add(1, Ordering::Relaxed);
                self.counters.t0.fetch_add(1, Ordering::Relaxed);
                return self.accepted_response(
                    hit.intent,
                    hit.confidence,
                    "t0_verified_cache",
                    "verified cache hit for the current artifact generation",
                    started,
                    true,
                    Some(identity.clone()),
                    None,
                    None,
                    vec![json!({"tier": "t0_verified_cache", "outcome": "hit"})],
                );
            }
        }

        if text.is_empty() {
            return self.abstain("t1_structural", "empty input", started, identity, vec![]);
        }

        // T1 — deterministic structural evidence.
        let structural = inspect_structural_guard(text, "", 0.0, &BTreeSet::new());
        let blocked = matches!(
            structural,
            StructuralStatus::RevokedSkill
                | StructuralStatus::AdversarialWording
                | StructuralStatus::NegatedIntent
                | StructuralStatus::QuotedIntent
                | StructuralStatus::MultiIntent
        );
        let mut trace = vec![json!({
            "tier": "t1_structural",
            "outcome": if blocked { "abstain" } else { "clear" },
            "status": structural.as_str(),
        })];
        if blocked {
            return self.abstain(
                "t1_structural",
                &format!("structural guard: {}", structural.as_str()),
                started,
                identity,
                trace,
            );
        }

        let Some(artifact) = artifact else {
            // Cold start: with learning attached, an unknown request is exactly
            // the observation the teacher path exists for. Without learning this
            // remains the V8.4 abstention.
            return self.learning_tier(
                text,
                None,
                None,
                "t2_sparse_knowledge",
                "no active knowledge artifact",
                started,
                identity,
                trace,
            );
        };

        // T2 — learned sparse knowledge, before the optional verifier so T3 is a
        // real, observable decision rather than a formality.
        let decision = artifact.decide_base(text);
        trace.push(json!({
            "tier": "t2_sparse_knowledge",
            "outcome": if decision.accepted { "accept" } else { "reject" },
            "intent": decision.intent,
            "confidence": decision.confidence,
            "reason": decision.rejection_reason,
        }));
        if !decision.accepted {
            return self.learning_tier(
                text,
                Some(&artifact),
                Some(&decision),
                "t2_sparse_knowledge",
                "local knowledge rejected the input",
                started,
                identity,
                trace,
            );
        }
        if decision.confidence >= self.confident_prob {
            let hit = CachedDecision {
                intent: decision.intent.clone().unwrap_or_default(),
                confidence: decision.confidence,
            };
            self.remember(text, &identity, &hit);
            return self.accepted_response(
                decision.intent.clone().unwrap_or_default(),
                decision.confidence,
                "t2_sparse_knowledge",
                &format!(
                    "accepted above the {:.2} confidence floor",
                    self.confident_prob
                ),
                started,
                false,
                identity,
                Some(&decision),
                None,
                trace,
            );
        }

        // T3 — compact candidate-conditioned verification.
        if let Some(verifier) = artifact.semantic_verifier() {
            let top = decision.intent.clone().unwrap_or_default();
            let top_description = verifier
                .spec
                .descriptions
                .get(&top)
                .cloned()
                .unwrap_or_else(|| humanize(&top));
            let top_score = verifier.score(text, &top_description);
            let alternatives = top_alternative_labels(&artifact, text, &top, 4);
            let alternative_max = alternatives
                .iter()
                .map(|label| {
                    let description = verifier
                        .spec
                        .descriptions
                        .get(label)
                        .cloned()
                        .unwrap_or_else(|| humanize(label));
                    verifier.score(text, &description)
                })
                .fold(0.0f64, f64::max);
            let margin = top_score - alternative_max;
            let confirmed =
                top_score >= verifier.spec.accept_threshold && margin >= verifier.spec.min_margin;
            trace.push(json!({
                "tier": "t3_compact_verifier",
                "outcome": if confirmed { "accept" } else { "abstain" },
                "score": top_score,
                "threshold": verifier.spec.accept_threshold,
                "alternative_max": alternative_max,
                "margin": margin,
                "candidates_compared": alternatives.len() + 1,
            }));
            if confirmed {
                let hit = CachedDecision {
                    intent: top.clone(),
                    confidence: decision.confidence,
                };
                self.remember(text, &identity, &hit);
                let verifier_json = json!({
                    "available": true,
                    "score": top_score,
                    "threshold": verifier.spec.accept_threshold,
                    "alternative_max": alternative_max,
                    "margin": margin,
                });
                return self.accepted_response(
                    top,
                    decision.confidence,
                    "t3_compact_verifier",
                    "borderline artifact acceptance confirmed by the compact verifier",
                    started,
                    false,
                    identity,
                    Some(&decision),
                    Some(verifier_json),
                    trace,
                );
            }
            return self.learning_tier(
                text,
                Some(&artifact),
                Some(&decision),
                "t3_compact_verifier",
                "compact verifier did not confirm the borderline intent",
                started,
                identity,
                trace,
            );
        }

        // T4 — optional semantic encoder confirmation.
        self.semantic_tier(text, &artifact, &decision, started, identity, trace)
    }

    #[cfg(feature = "semantic")]
    fn semantic_tier(
        &self,
        text: &str,
        artifact: &KnowledgeArtifact,
        decision: &ArtifactDecision,
        started: Instant,
        identity: Option<(String, String, u64)>,
        mut trace: Vec<Value>,
    ) -> Value {
        if !crate::semantic::escalation_enabled() {
            trace.push(json!({
                "tier": "t4_semantic_encoder",
                "outcome": "skipped",
                "reason": "semantic escalation disabled",
            }));
            return self.learning_tier(
                text,
                Some(artifact),
                Some(decision),
                "t4_semantic_encoder",
                "evidence insufficient and semantic escalation is disabled",
                started,
                identity,
                trace,
            );
        }
        let labels = known_labels(artifact);
        if labels.is_empty() {
            return self.learning_tier(
                text,
                Some(artifact),
                Some(decision),
                "t4_semantic_encoder",
                "artifact exposes no known labels for semantic confirmation",
                started,
                identity,
                trace,
            );
        }
        let descriptions: Vec<String> = labels.iter().map(|label| humanize(label)).collect();
        match crate::semantic::best_candidate(text, &descriptions) {
            Ok(match_result) => {
                let threshold = crate::semantic::accept_similarity();
                let best_label = labels[match_result.best_index].clone();
                let confirms = match_result.best_similarity >= threshold
                    && match_result.margin >= 0.01
                    && decision.intent.as_deref() == Some(best_label.as_str());
                trace.push(json!({
                    "tier": "t4_semantic_encoder",
                    "outcome": if confirms { "accept" } else { "abstain" },
                    "model": match_result.model,
                    "best_similarity": match_result.best_similarity,
                    "second_similarity": match_result.second_similarity,
                    "threshold": threshold,
                    "confirmed_label": best_label,
                }));
                if confirms {
                    let hit = CachedDecision {
                        intent: best_label.clone(),
                        confidence: match_result.best_similarity,
                    };
                    self.remember(text, &identity, &hit);
                    return self.accepted_response(
                        best_label,
                        match_result.best_similarity,
                        "t4_semantic_encoder",
                        "borderline intent confirmed by the semantic encoder",
                        started,
                        false,
                        identity,
                        Some(decision),
                        None,
                        trace,
                    );
                }
                self.learning_tier(
                    text,
                    Some(artifact),
                    Some(decision),
                    "t4_semantic_encoder",
                    "semantic encoder did not confirm the borderline intent",
                    started,
                    identity,
                    trace,
                )
            }
            Err(error) => {
                trace.push(json!({
                    "tier": "t4_semantic_encoder",
                    "outcome": "unavailable",
                    "reason": error,
                }));
                self.learning_tier(
                    text,
                    Some(artifact),
                    Some(decision),
                    "t4_semantic_encoder",
                    "semantic tier unavailable; abstaining instead of guessing",
                    started,
                    identity,
                    trace,
                )
            }
        }
    }

    #[cfg(not(feature = "semantic"))]
    fn semantic_tier(
        &self,
        _text: &str,
        _artifact: &KnowledgeArtifact,
        _decision: &ArtifactDecision,
        started: Instant,
        identity: Option<(String, String, u64)>,
        mut trace: Vec<Value>,
    ) -> Value {
        trace.push(json!({
            "tier": "t4_semantic_encoder",
            "outcome": "unavailable",
            "reason": "this build does not link an ONNX encoder",
        }));
        self.learning_tier(
            _text,
            Some(_artifact),
            Some(_decision),
            "t4_semantic_encoder",
            "evidence insufficient and no local semantic tier is linked",
            started,
            identity,
            trace,
        )
    }

    /// T5/T6 — consult an authorized teacher and record candidate knowledge.
    ///
    /// The reply is never served. It is quarantined, must be compiled into a
    /// candidate and independently validated before it can influence a decision.
    /// Without learning, this is the V8.4 abstention path unchanged.
    #[allow(clippy::too_many_arguments)]
    fn learning_tier(
        &self,
        text: &str,
        artifact: Option<&KnowledgeArtifact>,
        decision: Option<&ArtifactDecision>,
        local_tier: &str,
        reason: &str,
        started: Instant,
        identity: Option<(String, String, u64)>,
        trace: Vec<Value>,
    ) -> Value {
        let Some(learning) = &self.learning else {
            return match (artifact, decision) {
                (Some(artifact), Some(decision)) => {
                    self.rejected_response(artifact, decision, local_tier, started, identity, trace)
                }
                _ => self.abstain("t6_abstain", reason, started, identity, trace),
            };
        };
        if !learning.enabled() {
            return match (artifact, decision) {
                (Some(artifact), Some(decision)) => {
                    self.rejected_response(artifact, decision, local_tier, started, identity, trace)
                }
                _ => self.abstain("t6_abstain", reason, started, identity, trace),
            };
        }
        let labels = artifact.map(all_known_labels).unwrap_or_default();
        let (intent, confidence) = match decision {
            Some(decision) => (decision.intent.as_deref(), decision.confidence),
            None => (None, 0.0),
        };
        let summary = learning.observe(text, &self.domain, intent, confidence, labels);
        self.record("t5_teacher");
        self.counters.abstained.fetch_add(1, Ordering::Relaxed);
        let mut trace = trace;
        trace.push(json!({
            "tier": "t5_teacher",
            "outcome": "candidate_recorded",
            "local_tier": local_tier,
        }));
        json!({
            "tenant": self.tenant,
            "tier": "t5_teacher",
            "accepted": false,
            "abstained": true,
            "intent": Value::Null,
            "confidence": 0.0,
            "reason": reason,
            "local_tier": local_tier,
            "candidate": summary,
            "cached": false,
            "artifact": artifact_summary(identity),
            "artifact_signals": decision.map(|decision| &decision.signals),
            "verifier": Value::Null,
            "semantic_used": false,
            "tiers": trace,
            "elapsed_us": started.elapsed().as_secs_f64() * 1e6,
            "action_authorized": false,
            "note": "teacher evidence is quarantined candidate data and is never a serving decision",
        })
    }

    fn remember(
        &self,
        text: &str,
        identity: &Option<(String, String, u64)>,
        decision: &CachedDecision,
    ) {
        let Some(identity) = identity else {
            return;
        };
        self.artifacts
            .fire_hook(RaceBoundary::DuringCachePublication);
        if !self
            .artifacts
            .is_snapshot_current(&identity.0, &identity.1, identity.2)
        {
            // Do not publish a cache entry for a generation that was revoked or superseded.
            return;
        }
        let mut cache = self.cache.lock();
        if cache.len() >= CACHE_CAPACITY {
            if let Some(key) = cache.keys().next().cloned() {
                cache.remove(&key);
            }
        }
        cache.insert(Self::cache_key(text, identity), decision.clone());
    }

    #[allow(clippy::too_many_arguments)]
    fn accepted_response(
        &self,
        intent: String,
        confidence: f64,
        tier: &str,
        reason: &str,
        started: Instant,
        cached: bool,
        identity: Option<(String, String, u64)>,
        artifact_decision: Option<&ArtifactDecision>,
        verifier: Option<Value>,
        trace: Vec<Value>,
    ) -> Value {
        self.record(tier);
        self.counters.resolved.fetch_add(1, Ordering::Relaxed);
        if let Some(learning) = &self.learning {
            learning.note_local_success();
        }
        json!({
            "tenant": self.tenant,
            "tier": tier,
            "accepted": true,
            "abstained": false,
            "intent": intent,
            "confidence": confidence,
            "reason": reason,
            "cached": cached,
            "artifact": artifact_summary(identity),
            "artifact_signals": artifact_decision.map(|d| &d.signals),
            "verifier": verifier,
            "semantic_used": tier == "t4_semantic_encoder",
            "tiers": trace,
            "elapsed_us": started.elapsed().as_secs_f64() * 1e6,
            "action_authorized": false,
        })
    }

    fn rejected_response(
        &self,
        artifact: &KnowledgeArtifact,
        decision: &ArtifactDecision,
        tier: &str,
        started: Instant,
        identity: Option<(String, String, u64)>,
        trace: Vec<Value>,
    ) -> Value {
        self.record(tier);
        self.counters.abstained.fetch_add(1, Ordering::Relaxed);
        json!({
            "tenant": self.tenant,
            "tier": tier,
            "accepted": false,
            "abstained": true,
            "intent": Value::Null,
            "confidence": decision.confidence,
            "reason": decision.rejection_reason,
            "cached": false,
            "artifact": artifact_summary(identity),
            "artifact_signals": decision.signals,
            "verifier": Value::Null,
            "semantic_used": false,
            "tiers": trace,
            "capabilities": artifact.capabilities.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
            "elapsed_us": started.elapsed().as_secs_f64() * 1e6,
            "action_authorized": false,
        })
    }

    fn abstain(
        &self,
        tier: &str,
        reason: &str,
        started: Instant,
        identity: Option<(String, String, u64)>,
        trace: Vec<Value>,
    ) -> Value {
        self.record(tier);
        self.counters.abstained.fetch_add(1, Ordering::Relaxed);
        json!({
            "tenant": self.tenant,
            "tier": tier,
            "accepted": false,
            "abstained": true,
            "intent": Value::Null,
            "confidence": 0.0,
            "reason": reason,
            "cached": false,
            "artifact": artifact_summary(identity),
            "artifact_signals": Value::Null,
            "verifier": Value::Null,
            "semantic_used": false,
            "tiers": trace,
            "elapsed_us": started.elapsed().as_secs_f64() * 1e6,
            "action_authorized": false,
        })
    }

    pub fn status(&self) -> Value {
        let total = self.counters.total.load(Ordering::Relaxed);
        let t4 = self.counters.t4.load(Ordering::Relaxed);
        let resolved = self.counters.resolved.load(Ordering::Relaxed);
        let abstained = self.counters.abstained.load(Ordering::Relaxed);
        json!({
            "tenant": self.tenant,
            "enabled": self.enabled,
            "confident_prob": self.confident_prob,
            "semantic_linked": crate::semantic::LINKED,
            "tiers": {
                "t0_verified_cache": self.counters.t0.load(Ordering::Relaxed),
                "t1_structural": self.counters.t1.load(Ordering::Relaxed),
                "t2_sparse_knowledge": self.counters.t2.load(Ordering::Relaxed),
                "t3_compact_verifier": self.counters.t3.load(Ordering::Relaxed),
                "t4_semantic_encoder": t4,
                "t5_teacher": self.counters.t5.load(Ordering::Relaxed),
                "t6_abstain": self.counters.t6.load(Ordering::Relaxed),
            },
            "total": total,
            "resolved": self.counters.resolved.load(Ordering::Relaxed),
            "abstained": self.counters.abstained.load(Ordering::Relaxed),
            "encoder_avoidance": if total == 0 { Value::Null } else { json!(1.0 - t4 as f64 / total as f64) },
            "resolution_rate": if total == 0 { Value::Null } else { json!(resolved as f64 / total as f64) },
            "abstention_rate": if total == 0 { Value::Null } else { json!(abstained as f64 / total as f64) },
            "avoidance_note": "encoder_avoidance includes abstentions; report resolution_rate at the same operating point before comparing avoidance",
            "cache_entries": self.cache.lock().len(),
            "teacher": self
                .learning
                .as_ref()
                .map(|learning| learning.status()["teacher"].clone())
                .unwrap_or_else(|| json!("unavailable (no learning service attached)")),
            "learning": self
                .learning
                .as_ref()
                .map(|learning| {
                    json!({
                        "enabled": learning.enabled(),
                        "store": learning.store().status(),
                    })
                })
                .unwrap_or(Value::Null),
        })
    }
}

/// Every known intent label, for teacher candidate lists. Background classes are
/// excluded: a teacher must never be asked to confirm a rejection class.
fn all_known_labels(artifact: &KnowledgeArtifact) -> Vec<String> {
    let mut labels: Vec<String> = artifact
        .classifier
        .classes
        .iter()
        .filter(|label| !label.starts_with("__background__"))
        .cloned()
        .collect();
    labels.sort();
    labels
}

fn artifact_summary(identity: Option<(String, String, u64)>) -> Value {
    match identity {
        Some((id, sha, generation)) => json!({
            "artifact_id": id,
            "sha256": sha,
            "generation": generation,
        }),
        None => Value::Null,
    }
}

#[cfg(feature = "semantic")]
fn known_labels(artifact: &KnowledgeArtifact) -> Vec<String> {
    let mut labels: Vec<String> = artifact
        .classifier
        .classes
        .iter()
        .filter(|label| !label.starts_with("__background__"))
        .cloned()
        .collect();
    labels.sort();
    labels
}

fn humanize(label: &str) -> String {
    label
        .trim_start_matches("__background___")
        .replace(['_', '-'], " ")
        .to_ascii_lowercase()
}

/// Most plausible alternatives for the verifier margin. Using the classifier's
/// own top candidates keeps the comparison relevant instead of averaging over
/// classes that were already ruled out.
fn top_alternative_labels(
    artifact: &KnowledgeArtifact,
    text: &str,
    top: &str,
    count: usize,
) -> Vec<String> {
    let mut probabilities: Vec<(String, f64)> = artifact
        .class_probabilities(text)
        .into_iter()
        .filter(|(label, _)| label != top)
        .collect();
    probabilities.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    probabilities
        .into_iter()
        .take(count)
        .map(|(label, _)| label)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn humanize_turns_labels_into_descriptions() {
        assert_eq!(humanize("Refund_not_showing_up"), "refund not showing up");
        assert_eq!(humanize("card-arrival"), "card arrival");
    }

    #[test]
    fn cache_key_changes_with_generation() {
        let a = ("id".to_string(), "sha".to_string(), 1u64);
        let b = ("id".to_string(), "sha".to_string(), 2u64);
        assert_ne!(
            CascadeService::cache_key("refund", &a),
            CascadeService::cache_key("refund", &b)
        );
        assert_ne!(
            CascadeService::cache_key("refund", &a),
            CascadeService::cache_key("refund please", &a)
        );
    }
}
