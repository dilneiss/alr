//! Calibration at the decision boundary.
//!
//! V3 produced calibration artifacts but only the benchmark runner applied
//! them. This module moves calibration into the serving path and — more
//! importantly — makes every served decision say *which* number it used:
//!
//! ```text
//! raw_model_output          what the engine produced, untouched
//! raw_evidence_score        the uncalibrated score
//! calibrated_probability    probability after the versioned calibrator
//! decision_confidence       the number a policy may compare against a threshold
//! decision_status           confident | review | abstain
//! decision_strategy         lexical | semantic | hybrid | nli_rerank | ...
//! risk_class                informational .. irreversible
//! calibration_version       artifact set + integrity prefix, or "none"
//! ```
//!
//! Two invariants are enforced here rather than documented:
//!
//! 1. **Calibration never changes the answer.** It maps confidence only; the
//!    predicted label is read from the raw output and copied through.
//! 2. **Confidence never authorizes an action.** `action_authorized` is always
//!    false; privileged operations require a deterministic policy plus, for
//!    high risk classes, mandatory human approval.

use crate::cache_policy::{DecisionCacheEpoch, DecisionCacheStats, VersionedDecisionCache};
use crate::calibration::Calibrator;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

pub const CALIBRATION_MANIFEST: &str = "manifest.json";
pub const ENV_CALIBRATION_DIR: &str = "ALR_CALIBRATION_DIR";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskClass {
    /// A classification with no side effect (routing, tagging, ranking).
    Informational,
    /// An action whose effect can be undone.
    Reversible,
    /// A call to an external system.
    ExternalAction,
    /// Touches sensitive data or permissions.
    Sensitive,
    /// Moves money.
    Financial,
    /// Cannot be undone.
    Irreversible,
}

impl RiskClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Informational => "informational",
            Self::Reversible => "reversible",
            Self::ExternalAction => "external_action",
            Self::Sensitive => "sensitive",
            Self::Financial => "financial",
            Self::Irreversible => "irreversible",
        }
    }

    /// Whether a probabilistic result may be the sole basis for acting.
    pub fn allows_probabilistic_action(&self) -> bool {
        matches!(self, Self::Informational | Self::Reversible)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalibrationStatus {
    /// A verified artifact was applied.
    Calibrated,
    /// No artifact configured for this primitive; raw score used.
    Uncalibrated,
    /// An artifact exists but was rejected (integrity, engine, monotonicity).
    Rejected,
}

impl CalibrationStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Calibrated => "calibrated",
            Self::Uncalibrated => "uncalibrated",
            Self::Rejected => "rejected",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionStatus {
    Confident,
    Review,
    Abstain,
}

impl DecisionStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Confident => "confident",
            Self::Review => "review",
            Self::Abstain => "abstain",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionEnvelope {
    pub raw_model_output: Value,
    pub raw_evidence_score: f64,
    pub calibrated_probability: Option<f64>,
    pub decision_confidence: f64,
    pub decision_status: String,
    pub decision_strategy: String,
    pub risk_class: String,
    pub calibration_version: String,
    pub calibration_status: String,
    /// Always false. Kept explicit so no caller can mistake confidence for
    /// permission.
    pub action_authorized: bool,
    /// What a caller must do before acting on a high-risk class.
    pub authorization_required: String,
}

/// Real instrumented execution trace emitted by the runtime cascade (§17).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionExecutionTrace {
    pub strategy_used: String,
    pub sparse_calls: u32,
    pub encoder_calls: u32,
    pub nli_calls: u32,
    pub teacher_calls: u32,
    pub cache_hit: bool,
    pub abstained: bool,
    pub end_to_end_us: u128,
    pub stage_timings_us: Vec<(String, u128)>,
    pub calibration_version: String,
    pub calibration_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalibrationReport {
    pub version: String,
    pub status: String,
    pub engine: String,
    pub artifacts: Vec<String>,
    pub answers: BTreeMap<String, DecisionEnvelope>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalibrationEntry {
    pub primitive: String,
    pub path: String,
    pub sha256: String,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub examples_fit: usize,
    #[serde(default)]
    pub examples_validated: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalibrationManifestFile {
    pub schema: u32,
    pub engine_version: String,
    /// Engines whose decision path is unchanged relative to the one that fitted
    /// these artifacts. An artifact is rejected unless the running engine is
    /// listed here.
    #[serde(default)]
    pub compatible_engines: Vec<String>,
    pub artifacts: Vec<CalibrationEntry>,
    #[serde(default)]
    pub created: String,
    #[serde(default)]
    pub selection: String,
}

#[derive(Debug, Clone)]
pub struct DecisionPolicy {
    pub confident_at: f64,
    pub review_at: f64,
}

impl Default for DecisionPolicy {
    fn default() -> Self {
        Self {
            confident_at: 0.80,
            review_at: 0.60,
        }
    }
}

/// A loaded, verified calibration artifact set.
#[derive(Debug, Clone)]
pub struct CalibrationRuntime {
    dir: PathBuf,
    pub manifest: CalibrationManifestFile,
    pub manifest_sha256: String,
    pub version: String,
    calibrators: BTreeMap<String, Calibrator>,
    /// Primitives whose artifact was rejected, with the reason.
    pub rejected: BTreeMap<String, String>,
    pub policy: DecisionPolicy,
}

impl CalibrationRuntime {
    /// Resolve from `ALR_CALIBRATION_DIR`, else `models/calibration` next to the
    /// workspace.
    pub fn from_env(engine_version: &str) -> Option<Self> {
        let dir = std::env::var(ENV_CALIBRATION_DIR)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let local = PathBuf::from("models/calibration");
                if local.is_dir() {
                    local
                } else {
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("..")
                        .join("..")
                        .join("models")
                        .join("calibration")
                }
            });
        Self::load(&dir, engine_version).ok()
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Load and verify. A manifest that is missing is `Uncalibrated`; a manifest
    /// or artifact that fails verification is an error, and the caller must
    /// serve uncalibrated results rather than silently trusting it.
    pub fn load(dir: &Path, engine_version: &str) -> Result<Self, String> {
        let manifest_path = dir.join(CALIBRATION_MANIFEST);
        let bytes = std::fs::read(&manifest_path)
            .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
        let manifest: CalibrationManifestFile =
            serde_json::from_slice(&bytes).map_err(|e| format!("manifest: {e}"))?;
        if manifest.schema != 1 {
            return Err(format!(
                "unsupported calibration schema {}",
                manifest.schema
            ));
        }
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let manifest_sha256 = hex_lower(&hasher.finalize());
        let version = format!(
            "{}@{}",
            if manifest.created.is_empty() {
                "unversioned"
            } else {
                &manifest.created
            },
            &manifest_sha256[..12]
        );

        let compatible = engine_version == manifest.engine_version
            || manifest
                .compatible_engines
                .iter()
                .any(|e| e == engine_version);
        let mut calibrators = BTreeMap::new();
        let mut rejected = BTreeMap::new();
        for entry in &manifest.artifacts {
            if !compatible {
                rejected.insert(
                    entry.primitive.clone(),
                    format!(
                        "artifact engine `{}` is not compatible with running engine `{engine_version}`",
                        manifest.engine_version
                    ),
                );
                continue;
            }
            let path = dir.join(&entry.path);
            let file = match std::fs::read(&path) {
                Ok(file) => file,
                Err(e) => {
                    rejected.insert(entry.primitive.clone(), format!("{}: {e}", path.display()));
                    continue;
                }
            };
            let mut hasher = Sha256::new();
            hasher.update(&file);
            let digest = hex_lower(&hasher.finalize());
            if digest != entry.sha256 {
                rejected.insert(
                    entry.primitive.clone(),
                    format!(
                        "sha256 mismatch: artifact {digest} != manifest {}",
                        entry.sha256
                    ),
                );
                continue;
            }
            let parsed: Value = match serde_json::from_slice(&file) {
                Ok(v) => v,
                Err(e) => {
                    rejected.insert(entry.primitive.clone(), format!("invalid json: {e}"));
                    continue;
                }
            };
            let calibrator: Calibrator = match serde_json::from_value(parsed["calibrator"].clone())
            {
                Ok(c) => c,
                Err(e) => {
                    rejected.insert(entry.primitive.clone(), format!("calibrator: {e}"));
                    continue;
                }
            };
            if !calibrator.is_monotone() {
                rejected.insert(
                    entry.primitive.clone(),
                    "calibrator is not monotone and would reorder answers".into(),
                );
                continue;
            }
            calibrators.insert(entry.primitive.clone(), calibrator);
        }
        Ok(Self {
            dir: dir.to_path_buf(),
            manifest,
            manifest_sha256,
            version,
            calibrators,
            rejected,
            policy: DecisionPolicy::default(),
        })
    }

    pub fn with_policy(mut self, policy: DecisionPolicy) -> Self {
        self.policy = policy;
        self
    }

    pub fn calibrator(&self, primitive: &str) -> Option<&Calibrator> {
        self.calibrators.get(primitive)
    }

    pub fn artifact_descriptions(&self) -> Vec<String> {
        self.manifest
            .artifacts
            .iter()
            .map(|a| {
                format!(
                    "{}={}({} fit/{} val)",
                    a.primitive, a.method, a.examples_fit, a.examples_validated
                )
            })
            .collect()
    }

    pub fn overall_status(&self) -> CalibrationStatus {
        if !self.rejected.is_empty() && self.calibrators.is_empty() {
            CalibrationStatus::Rejected
        } else if self.calibrators.is_empty() {
            CalibrationStatus::Uncalibrated
        } else {
            CalibrationStatus::Calibrated
        }
    }

    /// Build one envelope for one answer.
    ///
    /// `probabilities` is the raw distribution; `predicted` is the label the
    /// engine chose. The label is never recomputed here.
    #[allow(clippy::too_many_arguments)]
    pub fn envelope(
        &self,
        primitive: &str,
        raw_confidence: f64,
        probabilities: &BTreeMap<String, f64>,
        predicted: &str,
        strategy: &str,
        risk: RiskClass,
        raw_output: Value,
    ) -> DecisionEnvelope {
        let calibrator = self.calibrators.get(primitive);
        let (calibrated_probability, status) = match calibrator {
            Some(calibrator) => {
                let calibrated = if probabilities.is_empty() {
                    calibrator.apply(raw_confidence)
                } else {
                    calibrator
                        .apply_distribution(probabilities)
                        .get(predicted)
                        .copied()
                        .unwrap_or_else(|| calibrator.apply(raw_confidence))
                };
                (Some(calibrated), CalibrationStatus::Calibrated)
            }
            None => {
                let status = if self.rejected.contains_key(primitive) {
                    CalibrationStatus::Rejected
                } else {
                    CalibrationStatus::Uncalibrated
                };
                (None, status)
            }
        };
        let decision_confidence = calibrated_probability.unwrap_or(raw_confidence);
        let decision_status = if decision_confidence >= self.policy.confident_at {
            DecisionStatus::Confident
        } else if decision_confidence >= self.policy.review_at {
            DecisionStatus::Review
        } else {
            DecisionStatus::Abstain
        };
        let authorization_required = if risk.allows_probabilistic_action() {
            "none (informational decision)".to_string()
        } else {
            "deterministic_policy + human approval".to_string()
        };
        DecisionEnvelope {
            raw_model_output: raw_output,
            raw_evidence_score: raw_confidence,
            calibrated_probability,
            decision_confidence,
            decision_status: decision_status.as_str().to_string(),
            decision_strategy: strategy.to_string(),
            risk_class: risk.as_str().to_string(),
            calibration_version: if calibrator.is_some() {
                self.version.clone()
            } else {
                "none".to_string()
            },
            calibration_status: status.as_str().to_string(),
            action_authorized: false,
            authorization_required,
        }
    }
}

/// Execution budget profile controlling cascade routing between fast local
/// classifiers, semantic encoders, and conservative abstention (§16, V7 §12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DecisionBudgetProfile {
    Minimal,
    Fast,
    #[default]
    Balanced,
    Accurate,
    HighAssurance,
    Adaptive,
}

impl DecisionBudgetProfile {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Minimal => "minimal",
            Self::Fast => "fast",
            Self::Balanced => "balanced",
            Self::Accurate => "accurate",
            Self::HighAssurance => "high_assurance",
            Self::Adaptive => "adaptive",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "minimal" => Self::Minimal,
            "fast" => Self::Fast,
            "balanced" => Self::Balanced,
            "accurate" => Self::Accurate,
            "high_assurance" | "high-assurance" => Self::HighAssurance,
            "adaptive" => Self::Adaptive,
            _ => Self::Balanced,
        }
    }
}

/// Hard execution resource envelope enforced per decision request (§12).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionBudget {
    pub profile: DecisionBudgetProfile,
    pub max_latency_us: u64,
    pub max_cpu_us: u64,
    pub max_semantic_calls: u32,
    pub max_teacher_calls: u32,
    pub max_memory_bytes: usize,
    pub max_retries: u32,
    pub max_depth: u32,
}

impl ExecutionBudget {
    pub fn for_profile(profile: DecisionBudgetProfile) -> Self {
        match profile {
            DecisionBudgetProfile::Minimal => Self {
                profile,
                max_latency_us: 250,
                max_cpu_us: 250,
                max_semantic_calls: 0,
                max_teacher_calls: 0,
                max_memory_bytes: 2 * 1024 * 1024,
                max_retries: 0,
                max_depth: 1,
            },
            DecisionBudgetProfile::Fast => Self {
                profile,
                max_latency_us: 1_000,
                max_cpu_us: 1_000,
                max_semantic_calls: 0,
                max_teacher_calls: 0,
                max_memory_bytes: 16 * 1024 * 1024,
                max_retries: 1,
                max_depth: 2,
            },
            DecisionBudgetProfile::Balanced => Self {
                profile,
                max_latency_us: 25_000,
                max_cpu_us: 20_000,
                max_semantic_calls: 1,
                max_teacher_calls: 0,
                max_memory_bytes: 64 * 1024 * 1024,
                max_retries: 1,
                max_depth: 3,
            },
            DecisionBudgetProfile::Accurate => Self {
                profile,
                max_latency_us: 100_000,
                max_cpu_us: 90_000,
                max_semantic_calls: 2,
                max_teacher_calls: 1,
                max_memory_bytes: 256 * 1024 * 1024,
                max_retries: 2,
                max_depth: 4,
            },
            DecisionBudgetProfile::HighAssurance => Self {
                profile,
                max_latency_us: 250_000,
                max_cpu_us: 200_000,
                max_semantic_calls: 4,
                max_teacher_calls: 2,
                max_memory_bytes: 512 * 1024 * 1024,
                max_retries: 3,
                max_depth: 6,
            },
            DecisionBudgetProfile::Adaptive => Self {
                profile,
                max_latency_us: 50_000,
                max_cpu_us: 40_000,
                max_semantic_calls: 1,
                max_teacher_calls: 1,
                max_memory_bytes: 128 * 1024 * 1024,
                max_retries: 2,
                max_depth: 4,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetExceededInfo {
    pub limit_name: String,
    pub observed: u64,
    pub limit: u64,
    pub fallback_mode: String,
}

/// Cooperative async/sync cancellation and resource budget tracker (§12).
#[derive(Debug)]
pub struct ExecutionBudgetController {
    pub budget: ExecutionBudget,
    started_at: Instant,
    cancelled: Arc<AtomicBool>,
    semantic_calls: AtomicU32Fallback,
    teacher_calls: AtomicU32Fallback,
    retries: AtomicU32Fallback,
    depth: AtomicU32Fallback,
    peak_memory_bytes: AtomicUsize,
}

#[derive(Debug, Default)]
struct AtomicU32Fallback(AtomicU64);

impl AtomicU32Fallback {
    fn fetch_add_bounded(&self, limit: u64) -> Result<u64, (u64, u64)> {
        let mut cur = self.0.load(Ordering::Acquire);
        loop {
            if cur >= limit {
                return Err((cur + 1, limit));
            }
            match self
                .0
                .compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return Ok(cur + 1),
                Err(actual) => cur = actual,
            }
        }
    }

    fn load(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

impl ExecutionBudgetController {
    pub fn new(budget: ExecutionBudget) -> Self {
        Self {
            budget,
            started_at: Instant::now(),
            cancelled: Arc::new(AtomicBool::new(false)),
            semantic_calls: AtomicU32Fallback::default(),
            teacher_calls: AtomicU32Fallback::default(),
            retries: AtomicU32Fallback::default(),
            depth: AtomicU32Fallback::default(),
            peak_memory_bytes: AtomicUsize::new(0),
        }
    }

    pub fn cancel_handle(&self) -> Arc<AtomicBool> {
        self.cancelled.clone()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn check_execution_allowed(
        &self,
        current_memory_bytes: usize,
    ) -> Result<(), BudgetExceededInfo> {
        let prev = self.peak_memory_bytes.load(Ordering::Acquire);
        if current_memory_bytes > prev {
            let _ = self.peak_memory_bytes.compare_exchange(
                prev,
                current_memory_bytes,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
        if self.is_cancelled() {
            return Err(BudgetExceededInfo {
                limit_name: "cancelled".into(),
                observed: 1,
                limit: 0,
                fallback_mode: "abstain_cancelled".into(),
            });
        }
        let elapsed_us = self.started_at.elapsed().as_micros() as u64;
        if elapsed_us > self.budget.max_latency_us {
            return Err(BudgetExceededInfo {
                limit_name: "max_latency_us".into(),
                observed: elapsed_us,
                limit: self.budget.max_latency_us,
                fallback_mode: "fast_local_or_abstain".into(),
            });
        }
        if current_memory_bytes > self.budget.max_memory_bytes {
            return Err(BudgetExceededInfo {
                limit_name: "max_memory_bytes".into(),
                observed: current_memory_bytes as u64,
                limit: self.budget.max_memory_bytes as u64,
                fallback_mode: "abstain_memory_cap".into(),
            });
        }
        Ok(())
    }

    pub fn try_consume_semantic(&self) -> Result<u64, BudgetExceededInfo> {
        self.check_execution_allowed(self.peak_memory_bytes.load(Ordering::Acquire))?;
        self.semantic_calls
            .fetch_add_bounded(self.budget.max_semantic_calls as u64)
            .map_err(|(obs, lim)| BudgetExceededInfo {
                limit_name: "max_semantic_calls".into(),
                observed: obs,
                limit: lim,
                fallback_mode: "skip_semantic_stay_fast".into(),
            })
    }

    pub fn try_consume_teacher(&self) -> Result<u64, BudgetExceededInfo> {
        self.check_execution_allowed(self.peak_memory_bytes.load(Ordering::Acquire))?;
        self.teacher_calls
            .fetch_add_bounded(self.budget.max_teacher_calls as u64)
            .map_err(|(obs, lim)| BudgetExceededInfo {
                limit_name: "max_teacher_calls".into(),
                observed: obs,
                limit: lim,
                fallback_mode: "abstain_or_review".into(),
            })
    }

    pub fn try_consume_retry(&self) -> Result<u64, BudgetExceededInfo> {
        self.retries
            .fetch_add_bounded(self.budget.max_retries as u64)
            .map_err(|(obs, lim)| BudgetExceededInfo {
                limit_name: "max_retries".into(),
                observed: obs,
                limit: lim,
                fallback_mode: "abort_retries".into(),
            })
    }

    pub fn try_enter_depth(&self) -> Result<u64, BudgetExceededInfo> {
        self.depth
            .fetch_add_bounded(self.budget.max_depth as u64)
            .map_err(|(obs, lim)| BudgetExceededInfo {
                limit_name: "max_depth".into(),
                observed: obs,
                limit: lim,
                fallback_mode: "stop_cascade_depth".into(),
            })
    }

    pub fn usage_snapshot(&self) -> serde_json::Value {
        serde_json::json!({
            "profile": self.budget.profile.as_str(),
            "elapsed_us": self.started_at.elapsed().as_micros(),
            "cancelled": self.is_cancelled(),
            "semantic_calls": self.semantic_calls.load(),
            "teacher_calls": self.teacher_calls.load(),
            "retries": self.retries.load(),
            "depth": self.depth.load(),
            "peak_memory_bytes": self.peak_memory_bytes.load(Ordering::Acquire),
        })
    }
}

/// Cascade routing recommendation returned by [`UnifiedDecisionService`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CascadeRoutePlan {
    pub profile: DecisionBudgetProfile,
    pub escalate_to_semantic: bool,
    pub force_abstain: bool,
    pub reason: String,
}

/// Canonical decision & calibration coordinator shared across REST, MCP, CLI,
/// Playground, and persisted compiled skills (§15, §16, V7 §5 & §12 & §22).
#[derive(Debug, Clone)]
pub struct UnifiedDecisionService {
    pub engine_version: String,
    pub calibration: Option<CalibrationRuntime>,
    pub default_profile: DecisionBudgetProfile,
    pub cache_epoch: DecisionCacheEpoch,
    cache: Option<Arc<VersionedDecisionCache<DecisionEnvelope>>>,
}

impl UnifiedDecisionService {
    pub fn from_env(engine_version: impl Into<String>) -> Self {
        let engine_version = engine_version.into();
        let calibration = CalibrationRuntime::from_env(&engine_version);
        let mut epoch = DecisionCacheEpoch {
            model_revision: engine_version.clone(),
            ..Default::default()
        };
        if let Some(ref rt) = calibration {
            epoch.calibration_version = rt.version.clone();
        }
        Self {
            engine_version,
            calibration,
            default_profile: DecisionBudgetProfile::Balanced,
            cache_epoch: epoch,
            cache: Some(Arc::new(VersionedDecisionCache::new(4096, 8 * 1024 * 1024))),
        }
    }

    pub fn with_calibration(
        engine_version: impl Into<String>,
        calibration: Option<CalibrationRuntime>,
    ) -> Self {
        let ver = engine_version.into();
        let mut epoch = DecisionCacheEpoch {
            model_revision: ver.clone(),
            ..Default::default()
        };
        if let Some(ref rt) = calibration {
            epoch.calibration_version = rt.version.clone();
        }
        Self {
            engine_version: ver,
            calibration,
            default_profile: DecisionBudgetProfile::Balanced,
            cache_epoch: epoch,
            cache: Some(Arc::new(VersionedDecisionCache::new(4096, 8 * 1024 * 1024))),
        }
    }

    pub fn with_profile(mut self, profile: DecisionBudgetProfile) -> Self {
        self.default_profile = profile;
        self.cache_epoch.budget_profile = profile.as_str().to_string();
        self
    }

    pub fn with_tenant(mut self, tenant_id: impl Into<String>) -> Self {
        self.cache_epoch.tenant_id = tenant_id.into();
        self
    }

    pub fn with_cache_limits(mut self, max_entries: usize, max_bytes: usize) -> Self {
        self.cache = Some(Arc::new(VersionedDecisionCache::new(
            max_entries,
            max_bytes,
        )));
        self
    }

    pub fn bump_skill_bank_revision(&mut self) {
        self.cache_epoch.skill_bank_revision += 1;
    }

    pub fn record_revocation(&mut self, skill_id: impl Into<String>) {
        self.cache_epoch.revoked_skills.insert(skill_id.into());
    }

    pub fn bump_drift_generation(&mut self) {
        self.cache_epoch.drift_generation += 1;
    }

    pub fn cache_stats(&self) -> Option<DecisionCacheStats> {
        self.cache.as_ref().map(|c| c.stats())
    }

    pub fn new_budget_controller(
        &self,
        profile: DecisionBudgetProfile,
    ) -> ExecutionBudgetController {
        ExecutionBudgetController::new(ExecutionBudget::for_profile(profile))
    }

    pub fn overall_status(&self) -> CalibrationStatus {
        match &self.calibration {
            Some(rt) => rt.overall_status(),
            None => CalibrationStatus::Uncalibrated,
        }
    }

    /// Evaluate whether a fast decision should accept locally, escalate to a
    /// semantic encoder, escalate for confirmation, or abstain under all 6 profiles.
    pub fn plan_cascade(
        &self,
        profile: DecisionBudgetProfile,
        fast_confidence: f64,
        margin: f64,
        novelty: f64,
        high_risk_domain: bool,
    ) -> CascadeRoutePlan {
        let calibrated = self
            .calibration
            .as_ref()
            .and_then(|rt| rt.calibrator("choice"))
            .map(|c| c.apply(fast_confidence))
            .unwrap_or(fast_confidence);
        match profile {
            DecisionBudgetProfile::Minimal => CascadeRoutePlan {
                profile,
                escalate_to_semantic: false,
                force_abstain: novelty > 0.72 || calibrated < 0.30,
                reason: "minimal budget stays strictly on deterministic/fast local path".into(),
            },
            DecisionBudgetProfile::Fast => CascadeRoutePlan {
                profile,
                escalate_to_semantic: false,
                force_abstain: (calibrated < 0.35 && novelty > 0.65) || novelty > 0.78,
                reason: "fast budget disables encoder escalation for sub-millisecond SLA".into(),
            },
            DecisionBudgetProfile::Accurate => CascadeRoutePlan {
                profile,
                escalate_to_semantic: true,
                force_abstain: novelty > 0.90,
                reason: "accurate budget executes semantic/hybrid path with extreme-novelty guard"
                    .into(),
            },
            DecisionBudgetProfile::HighAssurance => {
                let reject = novelty > 0.55 || calibrated < 0.50;
                CascadeRoutePlan {
                    profile,
                    escalate_to_semantic: !reject
                        && (calibrated < 0.90 || margin < 0.15 || high_risk_domain),
                    force_abstain: reject,
                    reason: if reject {
                        format!(
                            "high_assurance conservative abstention (cal={calibrated:.3}, nov={novelty:.3})"
                        )
                    } else {
                        "high_assurance mandates multi-signal verification".into()
                    },
                }
            }
            DecisionBudgetProfile::Balanced => {
                let uncertain = calibrated < 0.72 || margin < 0.08;
                CascadeRoutePlan {
                    profile,
                    escalate_to_semantic: uncertain,
                    force_abstain: novelty > 0.85,
                    reason: if uncertain {
                        format!(
                            "balanced escalation: calibrated={calibrated:.3}, margin={margin:.3}"
                        )
                    } else {
                        "fast path satisfied balanced confidence & margin gates".into()
                    },
                }
            }
            DecisionBudgetProfile::Adaptive => {
                let nov_gate = if high_risk_domain { 0.35 } else { 0.50 };
                let conf_gate = if high_risk_domain { 0.78 } else { 0.70 };
                if novelty > 0.76 {
                    CascadeRoutePlan {
                        profile,
                        escalate_to_semantic: false,
                        force_abstain: true,
                        reason: format!("adaptive novel-input abstention (novelty={novelty:.3})"),
                    }
                } else if calibrated < conf_gate || margin < 0.08 || novelty > nov_gate {
                    CascadeRoutePlan {
                        profile,
                        escalate_to_semantic: true,
                        force_abstain: false,
                        reason: format!(
                            "adaptive escalation (cal={calibrated:.3}, margin={margin:.3}, nov={novelty:.3})"
                        ),
                    }
                } else {
                    CascadeRoutePlan {
                        profile,
                        escalate_to_semantic: false,
                        force_abstain: false,
                        reason: "adaptive fast-exit accepted".into(),
                    }
                }
            }
        }
    }

    /// Epoch-safe lookup or compute for canonical envelopes.
    pub fn get_or_compute_envelope<F>(
        &self,
        risk: RiskClass,
        canonical_input: &str,
        compute: F,
    ) -> (DecisionEnvelope, bool)
    where
        F: FnOnce() -> DecisionEnvelope,
    {
        let risk_str = risk.as_str();
        if let Some(cache) = &self.cache {
            if let Some(hit) =
                cache.get_with_risk(&self.cache_epoch, Some(risk_str), canonical_input)
            {
                return (hit, true);
            }
            let computed = compute();
            cache.insert_with_risk(
                &self.cache_epoch,
                Some(risk_str),
                canonical_input,
                computed.clone(),
                512,
            );
            (computed, false)
        } else {
            (compute(), false)
        }
    }

    /// Build a canonical [`DecisionEnvelope`] ensuring calibration parity across all surfaces.
    #[allow(clippy::too_many_arguments)]
    pub fn envelope(
        &self,
        primitive: &str,
        raw_confidence: f64,
        probabilities: &BTreeMap<String, f64>,
        predicted: &str,
        strategy: &str,
        risk: RiskClass,
        raw_output: Value,
    ) -> DecisionEnvelope {
        match &self.calibration {
            Some(rt) => rt.envelope(
                primitive,
                raw_confidence,
                probabilities,
                predicted,
                strategy,
                risk,
                raw_output,
            ),
            None => {
                let authorization_required = if risk.allows_probabilistic_action() {
                    "none (informational decision)".to_string()
                } else {
                    "deterministic_policy + human approval".to_string()
                };
                let policy = DecisionPolicy::default();
                let status = if raw_confidence >= policy.confident_at {
                    DecisionStatus::Confident
                } else if raw_confidence >= policy.review_at {
                    DecisionStatus::Review
                } else {
                    DecisionStatus::Abstain
                };
                DecisionEnvelope {
                    raw_model_output: raw_output,
                    raw_evidence_score: raw_confidence,
                    calibrated_probability: None,
                    decision_confidence: raw_confidence,
                    decision_status: status.as_str().to_string(),
                    decision_strategy: strategy.to_string(),
                    risk_class: risk.as_str().to_string(),
                    calibration_version: "none".to_string(),
                    calibration_status: CalibrationStatus::Uncalibrated.as_str().to_string(),
                    action_authorized: false,
                    authorization_required,
                }
            }
        }
    }

    pub fn build_report(&self, answers: BTreeMap<String, DecisionEnvelope>) -> CalibrationReport {
        match &self.calibration {
            Some(rt) => CalibrationReport {
                version: rt.version.clone(),
                status: rt.overall_status().as_str().to_string(),
                engine: self.engine_version.clone(),
                artifacts: rt.artifact_descriptions(),
                answers,
            },
            None => {
                let mut report = uncalibrated_report(&self.engine_version);
                report.answers = answers;
                report
            }
        }
    }
}

/// An uncalibrated runtime used when no artifacts are configured. It refuses to
/// claim any calibration.
pub fn uncalibrated_report(engine: &str) -> CalibrationReport {
    CalibrationReport {
        version: "none".to_string(),
        status: CalibrationStatus::Uncalibrated.as_str().to_string(),
        engine: engine.to_string(),
        artifacts: Vec::new(),
        answers: BTreeMap::new(),
    }
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("alr-cal-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_calibration(dir: &Path, engine: &str, t: f64) -> String {
        let artifact = serde_json::json!({
            "schema": 1,
            "primitive": "choice",
            "engine_version": engine,
            "calibrator": {"kind": "temperature", "t": t}
        });
        let bytes = serde_json::to_vec_pretty(&artifact).unwrap();
        fs::write(dir.join("choice-v1.json"), &bytes).unwrap();
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let digest = hex_lower(&hasher.finalize());
        // Only the v3 artifact set declares forward compatibility with v4,
        // because the lexical decision path is unchanged between them.
        let compatible = if engine == "alr-semantic-v3" {
            vec!["alr-semantic-v4"]
        } else {
            Vec::new()
        };
        let manifest = serde_json::json!({
            "schema": 1,
            "engine_version": engine,
            "compatible_engines": compatible,
            "created": "2026-11-27",
            "artifacts": [{
                "primitive": "choice",
                "path": "choice-v1.json",
                "sha256": digest,
                "method": "temperature",
                "examples_fit": 134,
                "examples_validated": 70
            }]
        });
        fs::write(
            dir.join(CALIBRATION_MANIFEST),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        digest
    }

    #[test]
    fn calibrated_envelope_uses_artifact_and_states_version() {
        let dir = temp_dir("apply");
        write_calibration(&dir, "alr-semantic-v3", 3.5);
        let runtime = CalibrationRuntime::load(&dir, "alr-semantic-v4").unwrap();
        let mut probs = BTreeMap::new();
        probs.insert("it".to_string(), 0.51);
        probs.insert("no".to_string(), 0.49);
        let env = runtime.envelope(
            "choice",
            0.51,
            &probs,
            "it",
            "lexical",
            RiskClass::Informational,
            serde_json::json!({"choice": "it"}),
        );
        assert_eq!(env.calibration_status, "calibrated");
        assert_eq!(env.decision_strategy, "lexical");
        assert!(env.calibrated_probability.unwrap() < 0.80);
        assert!(!env.action_authorized);
        // The label is copied, never recomputed.
        assert_eq!(env.raw_model_output["choice"], "it");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn incompatible_engine_is_rejected_not_applied() {
        let dir = temp_dir("engine");
        write_calibration(&dir, "alr-semantic-v2", 3.5);
        let runtime = CalibrationRuntime::load(&dir, "alr-semantic-v4").unwrap();
        assert_eq!(runtime.overall_status(), CalibrationStatus::Rejected);
        assert!(runtime.rejected.contains_key("choice"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn corrupted_artifact_is_rejected() {
        let dir = temp_dir("corrupt");
        write_calibration(&dir, "alr-semantic-v3", 3.5);
        fs::write(dir.join("choice-v1.json"), b"{\"tampered\":true}").unwrap();
        let runtime = CalibrationRuntime::load(&dir, "alr-semantic-v4").unwrap();
        assert_eq!(runtime.overall_status(), CalibrationStatus::Rejected);
        assert!(runtime.calibrator("choice").is_none());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn high_risk_classes_require_deterministic_authorization() {
        let dir = temp_dir("risk");
        write_calibration(&dir, "alr-semantic-v3", 1.0);
        let runtime = CalibrationRuntime::load(&dir, "alr-semantic-v4").unwrap();
        let mut probs = BTreeMap::new();
        probs.insert("refund".to_string(), 0.9);
        for risk in [
            RiskClass::ExternalAction,
            RiskClass::Financial,
            RiskClass::Irreversible,
        ] {
            let env = runtime.envelope(
                "choice",
                0.9,
                &probs,
                "refund",
                "lexical",
                risk,
                serde_json::json!({}),
            );
            assert!(!env.action_authorized);
            assert!(env.authorization_required.contains("human approval"));
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_calibrator_is_reported_as_uncalibrated() {
        let dir = temp_dir("none");
        write_calibration(&dir, "alr-semantic-v3", 1.0);
        let runtime = CalibrationRuntime::load(&dir, "alr-semantic-v4").unwrap();
        let env = runtime.envelope(
            "noul",
            0.7,
            &BTreeMap::new(),
            "true",
            "lexical",
            RiskClass::Informational,
            serde_json::json!({}),
        );
        assert_eq!(env.calibration_status, "uncalibrated");
        assert_eq!(env.decision_confidence, 0.7);
        assert_eq!(env.calibration_version, "none");
        fs::remove_dir_all(&dir).ok();
    }
}
