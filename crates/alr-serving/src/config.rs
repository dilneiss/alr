//! Validated serving configuration.
//!
//! Every variable is parsed and range-checked at startup. An invalid value is a
//! hard error with the variable name in it; nothing is silently replaced by a
//! default. Binding off loopback without an API key is refused unless
//! `ALR_ALLOW_INSECURE_REMOTE=true` is set explicitly.

use crate::evidence::{EvaluationDatasetConfig, EvaluatorConfig, EvidenceMode};
use alr_models::decision_runtime::DecisionBudgetProfile;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

/// Default port. Chosen to avoid colliding with the full runtime (3000) and the
/// trading desk (3800).
pub const DEFAULT_PORT: u16 = 4100;
/// Default data directory for headless knowledge artifacts.
pub const DEFAULT_DATA_DIR: &str = "data/headless";
/// Engine version reported by calibration and decision artifacts.
pub const DEFAULT_ENGINE_VERSION: &str = "alr-semantic-v4";
/// Minimum accepted API key length when a key is configured.
pub const MIN_API_KEY_LEN: usize = 16;
/// Minimum accepted trusted-proxy secret length.
pub const MIN_PROXY_SECRET_LEN: usize = 16;

/// Operation-level permission. `Admin` implies every other permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Answer decisions and read status.
    Infer,
    /// Create a knowledge proposal.
    Propose,
    /// Run independent validation of a proposal.
    Validate,
    /// Record verified feedback into the learning store.
    Learn,
    /// Configure or consult a teacher provider.
    Teach,
    /// Promote a validated proposal to active.
    Promote,
    /// Revoke active knowledge.
    Revoke,
    /// Roll back, import or activate a knowledge artifact.
    Admin,
}

impl Permission {
    pub const ALL: [Permission; 8] = [
        Permission::Infer,
        Permission::Propose,
        Permission::Validate,
        Permission::Learn,
        Permission::Teach,
        Permission::Promote,
        Permission::Revoke,
        Permission::Admin,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Permission::Infer => "infer",
            Permission::Propose => "propose",
            Permission::Validate => "validate",
            Permission::Learn => "learn",
            Permission::Teach => "teach",
            Permission::Promote => "promote",
            Permission::Revoke => "revoke",
            Permission::Admin => "admin",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "infer" => Some(Permission::Infer),
            "propose" => Some(Permission::Propose),
            "validate" => Some(Permission::Validate),
            "learn" => Some(Permission::Learn),
            "teach" => Some(Permission::Teach),
            "promote" => Some(Permission::Promote),
            "revoke" => Some(Permission::Revoke),
            "admin" => Some(Permission::Admin),
            _ => None,
        }
    }

    /// `true` when holding `self` authorises `required`.
    pub fn implies(self, required: Permission) -> bool {
        self == Permission::Admin || self == required
    }
}

/// One authenticated principal, configured out of band.
///
/// Exactly one of `api_key` / `key_sha256` is set. The actor name comes from the
/// configuration, never from a request header.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrincipalConfig {
    pub actor: String,
    pub tenant: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_sha256: Option<String>,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    /// `true` when this identity is an automated evaluator or service, not a
    /// person. Automated validation is attributed to this identity and can never
    /// be reported as human supervision (V8.6 SEC-V86-1).
    #[serde(default)]
    pub automated: bool,
}

/// Which artifact profiles this process is allowed to serve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactProfile {
    /// Accept whatever the artifact declares, as long as it validates.
    Auto,
    /// Refuse artifacts without an embedded background rejection head.
    OpenWorld,
    /// Refuse artifacts that claim open-world rejection.
    ClosedWorld,
}

/// How calibration artifacts are resolved at startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalibrationMode {
    /// Use a verified artifact set when one is found, otherwise serve uncalibrated
    /// and say so (no invented confidence).
    Auto,
    /// Serve uncalibrated on purpose. Calibrated ECE is then undefined and is not
    /// fabricated for governance decisions.
    Off,
    /// Refuse to start unless a verified artifact set loads.
    Required,
}

/// How capability activation is governed for loaded semantic artifacts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityGovernanceMode {
    /// Default production policy: every semantic capability (`choice`, `noul`,
    /// `score`) must independently pass evaluation on trusted evidence, explicit
    /// governance approval, policy/dataset/artifact/generation matching, and
    /// unrevoked status before activation.
    Strict,
    /// Explicit legacy opt-in preserving pre-V9.5 bundled artifact behavior where
    /// validating/promoting an artifact activates all structurally supported
    /// semantic capabilities. Must never be enabled silently.
    LegacyArtifactBundle,
}

impl CapabilityGovernanceMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::LegacyArtifactBundle => "legacy_artifact_bundle",
        }
    }
}

/// Behavior when a dynamic capability has no authorized semantic grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityFallbackPolicy {
    /// Fall back explicitly to the deterministic training-free baseline evaluator
    /// and mark `capability_authorized = false` with an explicit reason.
    FallbackToBaseline,
    /// Refuse to guess when semantic authorization is missing/revoked and return
    /// an abstained response (`abstained = true`, `capability_authorized = false`).
    Abstain,
}

impl CapabilityFallbackPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FallbackToBaseline => "fallback_to_baseline",
            Self::Abstain => "abstain",
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_task_profiles() -> Vec<String> {
    vec!["default".to_string()]
}

fn default_domains() -> Vec<String> {
    vec!["*".to_string()]
}

/// Per-capability qualification policy thresholds and scope rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapabilityPolicyConfig {
    /// Minimum top-1 / primary accuracy required on the trusted capability dataset.
    pub min_accuracy: f64,
    /// Maximum acceptable false-acceptance rate on OOD / missing-candidate inputs.
    pub max_far: f64,
    /// Minimum exact agreement required for ordinal Score capability.
    #[serde(default)]
    pub min_exact_agreement: f64,
    /// Maximum normalized MAE permitted for Score capability.
    #[serde(default = "default_one")]
    pub max_mae: f64,
    /// Maximum expected calibration error permitted when configured.
    #[serde(default = "default_one")]
    pub max_ece: f64,
    /// Minimum OOD abstention rate required on trusted negative/OOD inputs.
    #[serde(default)]
    pub min_ood_abstention: f64,
    /// Action taken when no authorized semantic capability grant exists.
    pub fallback_policy: CapabilityFallbackPolicy,
    /// Domains allowed by this capability policy (`["*"]` permits any non-empty domain,
    /// while grants themselves bind to a concrete tenant/domain scope).
    #[serde(default = "default_domains")]
    pub allowed_domains: Vec<String>,
    /// Task profiles allowed under this capability policy (e.g. `["default"]`,
    /// or `["default", "sts_pair"]` for Score pair similarity).
    #[serde(default = "default_task_profiles")]
    pub allowed_task_profiles: Vec<String>,
    /// Require approver identity != capability evaluator identity.
    #[serde(default = "default_true")]
    pub require_distinct_approver: bool,
}

fn default_one() -> f64 {
    1.0
}

impl CapabilityPolicyConfig {
    pub fn default_choice() -> Self {
        Self {
            min_accuracy: 0.55,
            max_far: 0.25,
            min_exact_agreement: 0.0,
            max_mae: 1.0,
            max_ece: 0.35,
            min_ood_abstention: 0.0,
            fallback_policy: CapabilityFallbackPolicy::FallbackToBaseline,
            allowed_domains: default_domains(),
            allowed_task_profiles: default_task_profiles(),
            require_distinct_approver: true,
        }
    }

    pub fn default_noul() -> Self {
        Self {
            min_accuracy: 0.60,
            max_far: 0.25,
            min_exact_agreement: 0.0,
            max_mae: 1.0,
            max_ece: 0.35,
            min_ood_abstention: 0.0,
            fallback_policy: CapabilityFallbackPolicy::FallbackToBaseline,
            allowed_domains: default_domains(),
            allowed_task_profiles: default_task_profiles(),
            require_distinct_approver: true,
        }
    }

    pub fn default_score() -> Self {
        Self {
            min_accuracy: 0.50,
            max_far: 0.30,
            min_exact_agreement: 0.50,
            max_mae: 0.30,
            max_ece: 0.30,
            min_ood_abstention: 0.50,
            fallback_policy: CapabilityFallbackPolicy::FallbackToBaseline,
            allowed_domains: default_domains(),
            allowed_task_profiles: default_task_profiles(),
            require_distinct_approver: true,
        }
    }

    /// V2 deterministic SHA-256 digest binding a grant to exact binary64 thresholds and scopes.
    /// Existing V1 grants must be independently revalidated and approved.
    pub fn digest(&self, capability: &str) -> String {
        let canonical = serde_json::json!({
            "schema": 2,
            "capability": capability,
            "min_accuracy": format!("{:016x}", self.min_accuracy.to_bits()),
            "max_far": format!("{:016x}", self.max_far.to_bits()),
            "min_exact_agreement": format!("{:016x}", self.min_exact_agreement.to_bits()),
            "max_mae": format!("{:016x}", self.max_mae.to_bits()),
            "max_ece": format!("{:016x}", self.max_ece.to_bits()),
            "min_ood_abstention": format!("{:016x}", self.min_ood_abstention.to_bits()),
            "fallback_policy": self.fallback_policy.as_str(),
            "allowed_domains": self.allowed_domains,
            "allowed_task_profiles": self.allowed_task_profiles,
            "require_distinct_approver": self.require_distinct_approver,
        });
        alr_models::knowledge_artifact::sha256_hex(canonical.to_string().as_bytes())
    }
}

/// Complete capability policies for `choice`, `noul`, and `score`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapabilityPoliciesConfig {
    #[serde(default = "CapabilityPolicyConfig::default_choice")]
    pub choice: CapabilityPolicyConfig,
    #[serde(default = "CapabilityPolicyConfig::default_noul")]
    pub noul: CapabilityPolicyConfig,
    #[serde(default = "CapabilityPolicyConfig::default_score")]
    pub score: CapabilityPolicyConfig,
}

impl Default for CapabilityPoliciesConfig {
    fn default() -> Self {
        Self {
            choice: CapabilityPolicyConfig::default_choice(),
            noul: CapabilityPolicyConfig::default_noul(),
            score: CapabilityPolicyConfig::default_score(),
        }
    }
}

impl CapabilityPoliciesConfig {
    pub fn for_capability(&self, capability: &str) -> Option<&CapabilityPolicyConfig> {
        match capability {
            "choice" => Some(&self.choice),
            "noul" => Some(&self.noul),
            "score" => Some(&self.score),
            _ => None,
        }
    }

    pub fn policy_digest(&self, capability: &str) -> String {
        self.for_capability(capability)
            .map(|policy| policy.digest(capability))
            .unwrap_or_else(|| alr_models::knowledge_artifact::sha256_hex(capability.as_bytes()))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error("invalid value for {variable}: {message}")]
    Invalid { variable: String, message: String },
    #[error("{0}")]
    Other(String),
}

impl ServeError {
    fn invalid(variable: &str, message: impl Into<String>) -> Self {
        Self::Invalid {
            variable: variable.to_string(),
            message: message.into(),
        }
    }
}

/// Fully resolved configuration of one headless serving process.
#[derive(Debug, Clone)]
pub struct ServeConfig {
    pub bind_host: IpAddr,
    pub port: u16,
    pub api_key: Option<String>,
    pub principals: Vec<PrincipalConfig>,
    pub trust_proxy_secret: Option<String>,
    pub trusted_tenants: Vec<String>,
    pub proxy_permissions: Vec<Permission>,
    pub data_dir: PathBuf,
    pub log_level: String,
    pub max_concurrent_requests: usize,
    pub request_timeout: Duration,
    pub max_body_bytes: usize,
    pub execution_profile: DecisionBudgetProfile,
    pub cache_max_bytes: usize,
    pub knowledge_max_bytes: usize,
    pub tenant: String,
    pub engine_version: String,
    pub calibration_dir: Option<PathBuf>,
    pub calibration: CalibrationMode,
    pub artifact_dir: Option<PathBuf>,
    pub artifact_profile: ArtifactProfile,
    pub artifact_max_bytes: usize,
    pub artifact_min_accuracy: f32,
    pub artifact_max_far: f32,
    pub min_promotion_accuracy: f32,
    pub allow_insecure_remote: bool,
    /// Datasets the validator may evaluate against. Each entry is pinned by
    /// SHA-256; an artifact's dataset id must resolve here before validation.
    pub evaluation_datasets: Vec<EvaluationDatasetConfig>,
    /// Independent evaluators allowed to sign evidence bundles.
    pub evaluators: Vec<EvaluatorConfig>,
    pub evidence_mode: EvidenceMode,
    /// Serve the adaptive cascade. The canonical decision routes are unchanged;
    /// this controls the production cascade endpoint behaviour.
    pub cascade_enabled: bool,
    /// Artifact acceptance above this probability resolves at the compiled
    /// knowledge tier without consulting a verifier or encoder.
    pub cascade_confident_prob: f64,
    /// Independent external revocation checkpoint directory outside `data_dir`.
    pub revocation_authority_dir: Option<PathBuf>,
    /// Require an independent revocation authority to verify restores/generations.
    pub revocation_require_authority: bool,
    /// Stable identifier of the revocation authority.
    pub revocation_authority_id: String,
    /// Optional HMAC-SHA256 secret authenticating local & authority checkpoints.
    pub revocation_hmac_key: Option<String>,
    /// Teacher policy (identity, tenants, budgets, disclosure). Disabled by default.
    pub teacher: crate::teacher::TeacherConfig,
    /// Governed learning policy. Disabled by default.
    pub learning: crate::learning::LearningSettings,
    /// Capability activation governance mode (`Strict` by default).
    pub capability_governance: CapabilityGovernanceMode,
    /// Per-capability qualification thresholds, scopes and fallback policy.
    pub capability_policies: CapabilityPoliciesConfig,
    /// Minimum held-out ID validation samples required for continual semantic promotion.
    pub continual_min_validation_samples: usize,
    /// Minimum held-out OOD samples required for continual semantic promotion.
    pub continual_min_ood_samples: usize,
    /// Optional default independently approved dataset id for continual semantic validation.
    pub continual_default_eval_dataset: Option<String>,
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            bind_host: "127.0.0.1".parse().expect("loopback literal"),
            port: DEFAULT_PORT,
            api_key: None,
            principals: Vec::new(),
            trust_proxy_secret: None,
            trusted_tenants: Vec::new(),
            proxy_permissions: Permission::ALL.to_vec(),
            data_dir: PathBuf::from(DEFAULT_DATA_DIR),
            log_level: "info".to_string(),
            max_concurrent_requests: 256,
            request_timeout: Duration::from_millis(25_000),
            max_body_bytes: 1024 * 1024,
            execution_profile: DecisionBudgetProfile::Balanced,
            cache_max_bytes: 8 * 1024 * 1024,
            knowledge_max_bytes: 256 * 1024 * 1024,
            tenant: "default".to_string(),
            engine_version: DEFAULT_ENGINE_VERSION.to_string(),
            calibration_dir: None,
            calibration: CalibrationMode::Auto,
            artifact_dir: None,
            artifact_profile: ArtifactProfile::Auto,
            artifact_max_bytes: 64 * 1024 * 1024,
            artifact_min_accuracy: 0.80,
            artifact_max_far: 0.10,
            min_promotion_accuracy: 0.80,
            allow_insecure_remote: false,
            evaluation_datasets: Vec::new(),
            evaluators: Vec::new(),
            evidence_mode: EvidenceMode::Reevaluate,
            cascade_enabled: true,
            cascade_confident_prob: 0.45,
            revocation_authority_dir: None,
            revocation_require_authority: false,
            revocation_authority_id: "local-authority".to_string(),
            revocation_hmac_key: None,
            teacher: crate::teacher::TeacherConfig::default(),
            learning: crate::learning::LearningSettings::default(),
            capability_governance: CapabilityGovernanceMode::Strict,
            capability_policies: CapabilityPoliciesConfig::default(),
            continual_min_validation_samples: 4,
            continual_min_ood_samples: 2,
            continual_default_eval_dataset: None,
        }
    }
}

impl ServeConfig {
    /// Read and validate the process environment.
    pub fn from_env() -> Result<Self, ServeError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Read and validate configuration from an arbitrary lookup. Used by tests
    /// so the environment of the test process is never mutated.
    pub fn from_lookup<F>(lookup: F) -> Result<Self, ServeError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let mut cfg = Self::default();

        if let Some(raw) = lookup("ALR_BIND_HOST") {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(ServeError::invalid(
                    "ALR_BIND_HOST",
                    "must not be empty; use 127.0.0.1 for loopback",
                ));
            }
            cfg.bind_host = trimmed.parse::<IpAddr>().map_err(|_| {
                ServeError::invalid("ALR_BIND_HOST", format!("`{trimmed}` is not an IP address"))
            })?;
        }

        if let Some(raw) = lookup("ALR_PORT") {
            let port = parse_u64("ALR_PORT", &raw)?;
            if port == 0 || port > u16::MAX as u64 {
                return Err(ServeError::invalid(
                    "ALR_PORT",
                    format!("{port} is outside 1..=65535"),
                ));
            }
            cfg.port = port as u16;
        }

        if let Some(raw) = lookup("ALR_API_KEY") {
            let key = raw.trim().to_string();
            if key.len() < MIN_API_KEY_LEN {
                return Err(ServeError::invalid(
                    "ALR_API_KEY",
                    format!(
                        "must be at least {MIN_API_KEY_LEN} characters (a short key is not a secret)"
                    ),
                ));
            }
            cfg.api_key = Some(key);
        }

        if let Some(raw) = lookup("ALR_DATA_DIR") {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(ServeError::invalid(
                    "ALR_DATA_DIR",
                    "must not be empty; use a writable directory",
                ));
            }
            cfg.data_dir = PathBuf::from(trimmed);
        }

        if let Some(raw) = lookup("ALR_LOG_LEVEL") {
            let level = raw.trim().to_ascii_lowercase();
            if !matches!(
                level.as_str(),
                "trace" | "debug" | "info" | "warn" | "error"
            ) {
                return Err(ServeError::invalid(
                    "ALR_LOG_LEVEL",
                    format!("`{level}` is not one of trace, debug, info, warn, error"),
                ));
            }
            cfg.log_level = level;
        }

        if let Some(raw) = lookup("ALR_MAX_CONCURRENT_REQUESTS") {
            let value = parse_u64("ALR_MAX_CONCURRENT_REQUESTS", &raw)?;
            if !(1..=16_384).contains(&value) {
                return Err(ServeError::invalid(
                    "ALR_MAX_CONCURRENT_REQUESTS",
                    format!("{value} is outside 1..=16384"),
                ));
            }
            cfg.max_concurrent_requests = value as usize;
        }

        let timeout_raw =
            lookup("ALR_REQUEST_TIMEOUT").or_else(|| lookup("ALR_REQUEST_TIMEOUT_MS"));
        if let Some(raw) = timeout_raw {
            let ms = parse_duration_ms("ALR_REQUEST_TIMEOUT", &raw)?;
            if !(10..=600_000).contains(&ms) {
                return Err(ServeError::invalid(
                    "ALR_REQUEST_TIMEOUT",
                    format!("{ms} ms is outside 10..=600000 ms"),
                ));
            }
            cfg.request_timeout = Duration::from_millis(ms);
        }

        if let Some(raw) = lookup("ALR_MAX_BODY_BYTES") {
            let value = parse_u64("ALR_MAX_BODY_BYTES", &raw)?;
            if !(1024..=16 * 1024 * 1024).contains(&value) {
                return Err(ServeError::invalid(
                    "ALR_MAX_BODY_BYTES",
                    format!("{value} is outside 1024..=16777216 bytes"),
                ));
            }
            cfg.max_body_bytes = value as usize;
        }

        if let Some(raw) = lookup("ALR_EXECUTION_PROFILE") {
            let profile = raw.trim().to_ascii_lowercase();
            cfg.execution_profile = match profile.as_str() {
                "minimal" => DecisionBudgetProfile::Minimal,
                "fast" => DecisionBudgetProfile::Fast,
                "balanced" => DecisionBudgetProfile::Balanced,
                "accurate" => DecisionBudgetProfile::Accurate,
                "high_assurance" | "high-assurance" => DecisionBudgetProfile::HighAssurance,
                "adaptive" => DecisionBudgetProfile::Adaptive,
                other => {
                    return Err(ServeError::invalid(
                        "ALR_EXECUTION_PROFILE",
                        format!("`{other}` is not a supported execution profile"),
                    ))
                }
            };
        }

        if let Some(raw) = lookup("ALR_CACHE_MAX_BYTES") {
            let value = parse_u64("ALR_CACHE_MAX_BYTES", &raw)?;
            if !(64 * 1024..=1024 * 1024 * 1024).contains(&value) {
                return Err(ServeError::invalid(
                    "ALR_CACHE_MAX_BYTES",
                    format!("{value} is outside 65536..=1073741824 bytes"),
                ));
            }
            cfg.cache_max_bytes = value as usize;
        }

        if let Some(raw) = lookup("ALR_KNOWLEDGE_MAX_BYTES") {
            let value = parse_u64("ALR_KNOWLEDGE_MAX_BYTES", &raw)?;
            if !(1024 * 1024..=64 * 1024 * 1024 * 1024).contains(&value) {
                return Err(ServeError::invalid(
                    "ALR_KNOWLEDGE_MAX_BYTES",
                    format!("{value} is outside 1048576..=68719476736 bytes"),
                ));
            }
            cfg.knowledge_max_bytes = value as usize;
        }

        if let Some(raw) = lookup("ALR_TENANT") {
            let tenant = raw.trim().to_string();
            if tenant.is_empty()
                || tenant.len() > 96
                || !tenant
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                return Err(ServeError::invalid(
                    "ALR_TENANT",
                    "must be 1..=96 characters of [A-Za-z0-9_-]",
                ));
            }
            cfg.tenant = tenant;
        }

        if let Some(raw) = lookup("ALR_ENGINE_VERSION") {
            let version = raw.trim().to_string();
            if version.is_empty() {
                return Err(ServeError::invalid(
                    "ALR_ENGINE_VERSION",
                    "must not be empty",
                ));
            }
            cfg.engine_version = version;
        }

        if let Some(raw) = lookup("ALR_CALIBRATION_DIR") {
            let dir = raw.trim();
            if dir.is_empty() {
                return Err(ServeError::invalid(
                    "ALR_CALIBRATION_DIR",
                    "must not be empty; unset it to serve uncalibrated",
                ));
            }
            cfg.calibration_dir = Some(PathBuf::from(dir));
        }

        if let Some(raw) = lookup("ALR_CALIBRATION") {
            cfg.calibration = match raw.trim().to_ascii_lowercase().as_str() {
                "auto" => CalibrationMode::Auto,
                "off" | "none" => CalibrationMode::Off,
                "required" => CalibrationMode::Required,
                other => {
                    return Err(ServeError::invalid(
                        "ALR_CALIBRATION",
                        format!("`{other}` is not one of auto, off, required"),
                    ))
                }
            };
        }

        if let Some(raw) = lookup("ALR_MIN_PROMOTION_ACCURACY") {
            let value = raw.trim().parse::<f32>().map_err(|_| {
                ServeError::invalid(
                    "ALR_MIN_PROMOTION_ACCURACY",
                    format!("`{}` is not a number", raw.trim()),
                )
            })?;
            if !(0.5..=1.0).contains(&value) {
                return Err(ServeError::invalid(
                    "ALR_MIN_PROMOTION_ACCURACY",
                    format!("{value} is outside 0.5..=1.0"),
                ));
            }
            cfg.min_promotion_accuracy = value;
        }

        if let Some(raw) = lookup("ALR_ALLOW_INSECURE_REMOTE") {
            cfg.allow_insecure_remote = parse_bool("ALR_ALLOW_INSECURE_REMOTE", &raw)?;
        }

        let principals_path = lookup("ALR_PRINCIPALS").filter(|raw| !raw.trim().is_empty());
        if principals_path.is_some() && cfg.api_key.is_some() {
            return Err(ServeError::invalid(
                "ALR_PRINCIPALS",
                "cannot be combined with ALR_API_KEY; the principals file defines every \
                 credential and its identity",
            ));
        }
        if let Some(path) = principals_path {
            let text = std::fs::read_to_string(path.trim()).map_err(|e| {
                ServeError::invalid(
                    "ALR_PRINCIPALS",
                    format!("cannot read `{}`: {e}", path.trim()),
                )
            })?;
            cfg.principals = parse_principals_json(&text)?;
        } else if cfg.api_key.is_some() {
            // Legacy single-key mode: one principal, one fixed actor. A caller can
            // no longer choose a different actor name to satisfy governance.
            let actor = lookup("ALR_ACTOR")
                .map(|raw| raw.trim().to_string())
                .filter(|raw| !raw.is_empty())
                .unwrap_or_else(|| "operator".to_string());
            validate_actor("ALR_ACTOR", &actor)?;
            cfg.principals = vec![PrincipalConfig {
                actor,
                tenant: cfg.tenant.clone(),
                api_key: cfg.api_key.clone(),
                key_sha256: None,
                permissions: Permission::ALL.to_vec(),
                // A single-key deployment is operated by one person; it never
                // claims to be an automated evaluator.
                automated: false,
            }];
        }

        if let Some(raw) = lookup("ALR_TRUST_PROXY_SECRET") {
            let secret = raw.trim().to_string();
            if secret.len() < MIN_PROXY_SECRET_LEN {
                return Err(ServeError::invalid(
                    "ALR_TRUST_PROXY_SECRET",
                    format!("must be at least {MIN_PROXY_SECRET_LEN} characters"),
                ));
            }
            cfg.trust_proxy_secret = Some(secret);
        }

        if let Some(raw) = lookup("ALR_TRUSTED_TENANTS") {
            let tenants = parse_tenant_list(&raw)?;
            if !tenants.is_empty() {
                cfg.trusted_tenants = tenants;
            }
        }

        if let Some(raw) = lookup("ALR_PROXY_PERMISSIONS") {
            cfg.proxy_permissions = parse_permission_list("ALR_PROXY_PERMISSIONS", &raw)?;
        }

        if let Some(raw) = lookup("ALR_ARTIFACT_DIR") {
            let dir = raw.trim();
            if dir.is_empty() {
                return Err(ServeError::invalid(
                    "ALR_ARTIFACT_DIR",
                    "must not be empty; unset it to use <ALR_DATA_DIR>/artifacts",
                ));
            }
            cfg.artifact_dir = Some(PathBuf::from(dir));
        }

        if let Some(raw) = lookup("ALR_ARTIFACT_PROFILE") {
            cfg.artifact_profile = match raw.trim().to_ascii_lowercase().as_str() {
                "auto" => ArtifactProfile::Auto,
                "open_world" | "open-world" | "open" => ArtifactProfile::OpenWorld,
                "closed_world" | "closed-world" | "closed" => ArtifactProfile::ClosedWorld,
                other => {
                    return Err(ServeError::invalid(
                        "ALR_ARTIFACT_PROFILE",
                        format!("`{other}` is not one of auto, open_world, closed_world"),
                    ))
                }
            };
        }

        if let Some(raw) = lookup("ALR_ARTIFACT_MAX_BYTES") {
            let value = parse_u64("ALR_ARTIFACT_MAX_BYTES", &raw)?;
            if !(64 * 1024..=512 * 1024 * 1024).contains(&value) {
                return Err(ServeError::invalid(
                    "ALR_ARTIFACT_MAX_BYTES",
                    format!("{value} is outside 65536..=536870912 bytes"),
                ));
            }
            cfg.artifact_max_bytes = value as usize;
        }

        if let Some(raw) = lookup("ALR_ARTIFACT_MIN_ACCURACY") {
            let value = raw.trim().parse::<f32>().map_err(|_| {
                ServeError::invalid(
                    "ALR_ARTIFACT_MIN_ACCURACY",
                    format!("`{}` is not a number", raw.trim()),
                )
            })?;
            if !(0.5..=1.0).contains(&value) {
                return Err(ServeError::invalid(
                    "ALR_ARTIFACT_MIN_ACCURACY",
                    format!("{value} is outside 0.5..=1.0"),
                ));
            }
            cfg.artifact_min_accuracy = value;
        }

        if let Some(raw) = lookup("ALR_ARTIFACT_MAX_FAR") {
            let value = raw.trim().parse::<f32>().map_err(|_| {
                ServeError::invalid(
                    "ALR_ARTIFACT_MAX_FAR",
                    format!("`{}` is not a number", raw.trim()),
                )
            })?;
            if !(0.0..=1.0).contains(&value) {
                return Err(ServeError::invalid(
                    "ALR_ARTIFACT_MAX_FAR",
                    format!("{value} is outside 0..=1"),
                ));
            }
            cfg.artifact_max_far = value;
        }

        if let Some(raw) = lookup("ALR_EVIDENCE_MODE") {
            cfg.evidence_mode = EvidenceMode::parse(&raw)
                .map_err(|e| ServeError::invalid("ALR_EVIDENCE_MODE", e.to_string()))?;
        }

        if let Some(raw) = lookup("ALR_EVALUATION_DATASETS") {
            cfg.evaluation_datasets = serde_json::from_str(&raw).map_err(|e| {
                ServeError::invalid(
                    "ALR_EVALUATION_DATASETS",
                    format!("must be a JSON array of dataset descriptors: {e}"),
                )
            })?;
        }

        if let Some(raw) = lookup("ALR_EVALUATORS") {
            cfg.evaluators = serde_json::from_str(&raw).map_err(|e| {
                ServeError::invalid(
                    "ALR_EVALUATORS",
                    format!("must be a JSON array of evaluator descriptors: {e}"),
                )
            })?;
        }

        if let Some(raw) = lookup("ALR_REVOCATION_AUTHORITY_DIR") {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(ServeError::invalid(
                    "ALR_REVOCATION_AUTHORITY_DIR",
                    "must not be empty when set",
                ));
            }
            cfg.revocation_authority_dir = Some(PathBuf::from(trimmed));
        }

        if let Some(raw) = lookup("ALR_REVOCATION_REQUIRE_AUTHORITY") {
            cfg.revocation_require_authority =
                parse_bool("ALR_REVOCATION_REQUIRE_AUTHORITY", &raw)?;
        }

        if let Some(raw) = lookup("ALR_REVOCATION_AUTHORITY_ID") {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(ServeError::invalid(
                    "ALR_REVOCATION_AUTHORITY_ID",
                    "must not be empty",
                ));
            }
            cfg.revocation_authority_id = trimmed.to_string();
        }

        if let Some(raw) = lookup("ALR_REVOCATION_HMAC_KEY") {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                cfg.revocation_hmac_key = Some(trimmed.to_string());
            }
        }

        if let Some(raw) = lookup("ALR_CASCADE") {
            cfg.cascade_enabled = parse_bool("ALR_CASCADE", &raw)?;
        }

        if let Some(raw) = lookup("ALR_CASCADE_CONFIDENT_PROB") {
            let value = raw.trim().parse::<f64>().map_err(|_| {
                ServeError::invalid(
                    "ALR_CASCADE_CONFIDENT_PROB",
                    format!("`{}` is not a number", raw.trim()),
                )
            })?;
            if !(0.05..=0.99).contains(&value) {
                return Err(ServeError::invalid(
                    "ALR_CASCADE_CONFIDENT_PROB",
                    format!("{value} is outside 0.05..=0.99"),
                ));
            }
            cfg.cascade_confident_prob = value;
        }

        if cfg.trust_proxy_secret.is_some() {
            if cfg.trusted_tenants.is_empty() {
                cfg.trusted_tenants = vec![cfg.tenant.clone()];
            }
            if cfg.proxy_permissions.is_empty() {
                cfg.proxy_permissions = Permission::ALL.to_vec();
            }
        } else if !cfg.trusted_tenants.is_empty() || lookup("ALR_PROXY_PERMISSIONS").is_some() {
            return Err(ServeError::invalid(
                "ALR_TRUSTED_TENANTS",
                "proxy identity headers are only honoured with ALR_TRUST_PROXY_SECRET set",
            ));
        }

        cfg.teacher = crate::teacher::TeacherConfig::from_lookup(&lookup)
            .map_err(|message| ServeError::invalid("ALR_TEACHER", message))?;
        cfg.learning = crate::learning::LearningSettings::from_lookup(&lookup)
            .map_err(|message| ServeError::invalid("ALR_LEARNING", message))?;
        if let Some(raw) = lookup("ALR_CAPABILITY_GOVERNANCE") {
            cfg.capability_governance = match raw.trim().to_ascii_lowercase().as_str() {
                "strict" => CapabilityGovernanceMode::Strict,
                "legacy_artifact_bundle" => CapabilityGovernanceMode::LegacyArtifactBundle,
                other => {
                    return Err(ServeError::invalid(
                        "ALR_CAPABILITY_GOVERNANCE",
                        format!("`{other}` is not one of strict, legacy_artifact_bundle"),
                    ))
                }
            };
        }
        if let Some(raw) = lookup("ALR_CAPABILITY_POLICIES") {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                cfg.capability_policies = serde_json::from_str(trimmed).map_err(|err| {
                    ServeError::invalid(
                        "ALR_CAPABILITY_POLICIES",
                        format!("invalid JSON capability policies: {err}"),
                    )
                })?;
            }
        }
        if let Some(raw) = lookup("ALR_CONTINUAL_MIN_VALIDATION_SAMPLES") {
            let value = parse_u64("ALR_CONTINUAL_MIN_VALIDATION_SAMPLES", &raw)?;
            if value < 1 {
                return Err(ServeError::invalid(
                    "ALR_CONTINUAL_MIN_VALIDATION_SAMPLES",
                    "must be at least 1",
                ));
            }
            cfg.continual_min_validation_samples = value as usize;
        }
        if let Some(raw) = lookup("ALR_CONTINUAL_MIN_OOD_SAMPLES") {
            let value = parse_u64("ALR_CONTINUAL_MIN_OOD_SAMPLES", &raw)?;
            if value < 1 {
                return Err(ServeError::invalid(
                    "ALR_CONTINUAL_MIN_OOD_SAMPLES",
                    "must be at least 1",
                ));
            }
            cfg.continual_min_ood_samples = value as usize;
        }
        if let Some(raw) = lookup("ALR_CONTINUAL_EVAL_DATASET") {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                cfg.continual_default_eval_dataset = Some(trimmed.to_string());
            }
        }
        if cfg.learning.enabled && !cfg.teacher.enabled {
            // Learning without a teacher is allowed (human feedback only), but the
            // operator must know the teacher tier will abstain.
            tracing::warn!(
                "ALR_LEARNING is on without ALR_TEACHER; only human feedback will supervise"
            );
        }
        cfg.validate()?;
        Ok(cfg)
    }

    /// Cross-field validation. Called by [`Self::from_lookup`] and by `doctor`.
    pub fn validate(&self) -> Result<(), ServeError> {
        if !self.bind_host.is_loopback() && !self.requires_auth() && !self.allow_insecure_remote {
            return Err(ServeError::invalid(
                "ALR_BIND_HOST",
                "refusing to bind outside loopback without ALR_API_KEY or ALR_PRINCIPALS \
                 (set ALR_ALLOW_INSECURE_REMOTE=true to override explicitly)",
            ));
        }
        self.validate_principals()?;
        if self.data_dir.exists() && !self.data_dir.is_dir() {
            return Err(ServeError::invalid(
                "ALR_DATA_DIR",
                format!("{} exists and is not a directory", self.data_dir.display()),
            ));
        }
        if let Some(dir) = &self.calibration_dir {
            if !dir.exists() {
                return Err(ServeError::invalid(
                    "ALR_CALIBRATION_DIR",
                    format!(
                        "{} does not exist; unset the variable to serve uncalibrated",
                        dir.display()
                    ),
                ));
            }
        }
        if self.calibration == CalibrationMode::Required && self.calibration_dir.is_none() {
            let env_dir = std::env::var("ALR_CALIBRATION_DIR").unwrap_or_default();
            let local = PathBuf::from("models/calibration");
            if env_dir.trim().is_empty() && !local.is_dir() {
                return Err(ServeError::invalid(
                    "ALR_CALIBRATION",
                    "required but no calibration artifacts are available",
                ));
            }
        }
        if self.max_body_bytes < 1024 {
            return Err(ServeError::invalid(
                "ALR_MAX_BODY_BYTES",
                "must be at least 1024 bytes",
            ));
        }
        self.validate_evidence()?;
        self.validate_capability_policies()?;
        if self.continual_min_validation_samples == 0 {
            return Err(ServeError::invalid(
                "ALR_CONTINUAL_MIN_VALIDATION_SAMPLES",
                "must be at least 1",
            ));
        }
        if self.continual_min_ood_samples == 0 {
            return Err(ServeError::invalid(
                "ALR_CONTINUAL_MIN_OOD_SAMPLES",
                "must be at least 1",
            ));
        }
        Ok(())
    }

    fn validate_capability_policies(&self) -> Result<(), ServeError> {
        for (name, policy) in [
            ("choice", &self.capability_policies.choice),
            ("noul", &self.capability_policies.noul),
            ("score", &self.capability_policies.score),
        ] {
            for (field, val) in [
                ("min_accuracy", policy.min_accuracy),
                ("max_far", policy.max_far),
                ("min_exact_agreement", policy.min_exact_agreement),
                ("max_mae", policy.max_mae),
                ("max_ece", policy.max_ece),
                ("min_ood_abstention", policy.min_ood_abstention),
            ] {
                if !val.is_finite() || !(0.0..=1.0).contains(&val) {
                    return Err(ServeError::invalid(
                        "ALR_CAPABILITY_POLICIES",
                        format!("{name}.{field}={val} must be finite within 0.0..=1.0"),
                    ));
                }
            }
            if policy.allowed_task_profiles.is_empty() {
                return Err(ServeError::invalid(
                    "ALR_CAPABILITY_POLICIES",
                    format!("{name}.allowed_task_profiles must not be empty"),
                ));
            }
        }
        Ok(())
    }

    fn validate_evidence(&self) -> Result<(), ServeError> {
        let mut dataset_ids = BTreeSet::new();
        for dataset in &self.evaluation_datasets {
            if dataset.dataset_id.trim().is_empty() {
                return Err(ServeError::invalid(
                    "ALR_EVALUATION_DATASETS",
                    "every dataset needs a non-empty dataset_id",
                ));
            }
            if !dataset_ids.insert(dataset.dataset_id.clone()) {
                return Err(ServeError::invalid(
                    "ALR_EVALUATION_DATASETS",
                    format!("dataset id `{}` is declared twice", dataset.dataset_id),
                ));
            }
            if dataset.sha256.len() != 64 || !dataset.sha256.chars().all(|c| c.is_ascii_hexdigit())
            {
                return Err(ServeError::invalid(
                    "ALR_EVALUATION_DATASETS",
                    format!("dataset `{}` needs a 64-hex sha256", dataset.dataset_id),
                ));
            }
            if dataset.split.to_ascii_lowercase().contains("train") {
                return Err(ServeError::invalid(
                    "ALR_EVALUATION_DATASETS",
                    format!(
                        "dataset `{}` is pinned to a training split; validation requires an independent split",
                        dataset.dataset_id
                    ),
                ));
            }
            if !dataset.path.is_file() {
                return Err(ServeError::invalid(
                    "ALR_EVALUATION_DATASETS",
                    format!(
                        "dataset `{}` points to {}, which is not a readable file",
                        dataset.dataset_id,
                        dataset.path.display()
                    ),
                ));
            }
        }
        let mut evaluator_ids = BTreeSet::new();
        for evaluator in &self.evaluators {
            if evaluator.evaluator_id.trim().is_empty() || evaluator.revision.trim().is_empty() {
                return Err(ServeError::invalid(
                    "ALR_EVALUATORS",
                    "every evaluator needs an id and an implementation revision",
                ));
            }
            if !evaluator_ids.insert(evaluator.evaluator_id.clone()) {
                return Err(ServeError::invalid(
                    "ALR_EVALUATORS",
                    format!(
                        "evaluator id `{}` is declared twice",
                        evaluator.evaluator_id
                    ),
                ));
            }
            if evaluator.key.len() < MIN_API_KEY_LEN {
                return Err(ServeError::invalid(
                    "ALR_EVALUATORS",
                    format!(
                        "evaluator `{}` key is shorter than {MIN_API_KEY_LEN} characters",
                        evaluator.evaluator_id
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Directory holding imported artifacts and the activation registry.
    pub fn artifact_root(&self) -> PathBuf {
        self.artifact_dir
            .clone()
            .unwrap_or_else(|| self.data_dir.join("artifacts"))
    }

    /// Socket address the server binds to.
    pub fn bind_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind_host, self.port)
    }

    /// `true` when any credential is configured.
    pub fn requires_auth(&self) -> bool {
        !self.principals.is_empty() || self.api_key.is_some() || self.trust_proxy_secret.is_some()
    }

    /// Cross-check the principal list: one tenant per process, unique actors and
    /// credentials, at least one permission each.
    fn validate_principals(&self) -> Result<(), ServeError> {
        let mut actors = BTreeSet::new();
        let mut keys = BTreeSet::new();
        for (idx, principal) in self.principals.iter().enumerate() {
            validate_actor("ALR_PRINCIPALS", &principal.actor)?;
            if !actors.insert(principal.actor.clone()) {
                return Err(ServeError::invalid(
                    "ALR_PRINCIPALS",
                    format!(
                        "actor `{}` is declared twice; each principal needs its own name",
                        principal.actor
                    ),
                ));
            }
            if principal.tenant != self.tenant {
                return Err(ServeError::invalid(
                    "ALR_PRINCIPALS",
                    format!(
                        "principal `{}` targets tenant `{}`, but this process serves `{}`; \
                         a tenant needs its own process",
                        principal.actor, principal.tenant, self.tenant
                    ),
                ));
            }
            match (&principal.api_key, &principal.key_sha256) {
                (Some(key), None) => {
                    if key.len() < MIN_API_KEY_LEN {
                        return Err(ServeError::invalid(
                            "ALR_PRINCIPALS",
                            format!(
                                "principal `{}` has a key shorter than {MIN_API_KEY_LEN} characters",
                                principal.actor
                            ),
                        ));
                    }
                    if !keys.insert(format!("plain:{key}")) {
                        return Err(ServeError::invalid(
                            "ALR_PRINCIPALS",
                            "the same credential is assigned to more than one principal",
                        ));
                    }
                }
                (None, Some(digest)) => {
                    if digest.len() != 64 || !digest.chars().all(|c| c.is_ascii_hexdigit()) {
                        return Err(ServeError::invalid(
                            "ALR_PRINCIPALS",
                            format!(
                                "principal `{}` has a key_sha256 that is not 64 hex characters",
                                principal.actor
                            ),
                        ));
                    }
                    if !keys.insert(format!("sha:{}", digest.to_ascii_lowercase())) {
                        return Err(ServeError::invalid(
                            "ALR_PRINCIPALS",
                            "the same credential digest is assigned to more than one principal",
                        ));
                    }
                }
                _ => {
                    return Err(ServeError::invalid(
                        "ALR_PRINCIPALS",
                        format!(
                            "principal #{} must set exactly one of api_key or key_sha256",
                            idx + 1
                        ),
                    ));
                }
            }
            if principal.permissions.is_empty() {
                return Err(ServeError::invalid(
                    "ALR_PRINCIPALS",
                    format!("principal `{}` declares no permissions", principal.actor),
                ));
            }
        }
        Ok(())
    }

    /// Diagnostics that never include the API key value.
    pub fn redacted_summary(&self) -> serde_json::Value {
        serde_json::json!({
            "bind_host": self.bind_host.to_string(),
            "port": self.port,
            "api_key": match &self.api_key {
                Some(key) => format!("configured ({} chars, redacted)", key.chars().count()),
                None => "absent (loopback only)".to_string(),
            },
            "principals": self
                .principals
                .iter()
                .map(|p| serde_json::json!({
                    "actor": p.actor,
                    "tenant": p.tenant,
                    "credential": if p.api_key.is_some() { "inline (redacted)" } else { "sha256" },
                    "permissions": p.permissions.iter().map(|x| x.as_str()).collect::<Vec<_>>(),
                }))
                .collect::<Vec<_>>(),
            "trusted_proxy": self.trust_proxy_secret.is_some(),
            "revocation_authority_dir": self.revocation_authority_dir.as_ref().map(|d| d.display().to_string()),
            "revocation_require_authority": self.revocation_require_authority,
            "revocation_authority_id": self.revocation_authority_id,
            "revocation_hmac": self.revocation_hmac_key.as_ref().map(|_| "configured (redacted)".to_string()),
            "data_dir": self.data_dir.display().to_string(),
            "log_level": self.log_level,
            "max_concurrent_requests": self.max_concurrent_requests,
            "request_timeout_ms": self.request_timeout.as_millis() as u64,
            "max_body_bytes": self.max_body_bytes,
            "execution_profile": self.execution_profile.as_str(),
            "cache_max_bytes": self.cache_max_bytes,
            "knowledge_max_bytes": self.knowledge_max_bytes,
            "tenant": self.tenant,
            "engine_version": self.engine_version,
            "calibration_dir": self.calibration_dir.as_ref().map(|d| d.display().to_string()),
            "calibration": match self.calibration {
                CalibrationMode::Auto => "auto",
                CalibrationMode::Off => "off",
                CalibrationMode::Required => "required",
            },
            "min_promotion_accuracy": self.min_promotion_accuracy,
            "artifact_dir": self.artifact_root().display().to_string(),
            "artifact_profile": match self.artifact_profile {
                ArtifactProfile::Auto => "auto",
                ArtifactProfile::OpenWorld => "open_world",
                ArtifactProfile::ClosedWorld => "closed_world",
            },
            "artifact_max_bytes": self.artifact_max_bytes,
            "evidence_mode": self.evidence_mode.as_str(),
            "evaluation_datasets": self
                .evaluation_datasets
                .iter()
                .map(|d| serde_json::json!({
                    "dataset_id": d.dataset_id,
                    "split": d.split,
                    "sha256": d.sha256,
                }))
                .collect::<Vec<_>>(),
            "evaluators": self
                .evaluators
                .iter()
                .map(|e| serde_json::json!({
                    "evaluator_id": e.evaluator_id,
                    "revision": e.revision,
                }))
                .collect::<Vec<_>>(),
            "cascade_enabled": self.cascade_enabled,
            "cascade_confident_prob": self.cascade_confident_prob,
        })
    }
}

fn parse_u64(variable: &str, raw: &str) -> Result<u64, ServeError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ServeError::invalid(variable, "must not be empty"));
    }
    trimmed
        .parse::<u64>()
        .map_err(|_| ServeError::invalid(variable, format!("`{trimmed}` is not an integer")))
}

fn parse_bool(variable: &str, raw: &str) -> Result<bool, ServeError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        other => Err(ServeError::invalid(
            variable,
            format!("`{other}` is not a boolean (true/false)"),
        )),
    }
}

fn validate_actor(variable: &str, actor: &str) -> Result<(), ServeError> {
    if actor.is_empty()
        || actor.len() > 96
        || !actor
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | ':'))
    {
        return Err(ServeError::invalid(
            variable,
            "actor must be 1..=96 characters of [A-Za-z0-9-_.@:]",
        ));
    }
    Ok(())
}

fn parse_permission_list(variable: &str, raw: &str) -> Result<Vec<Permission>, ServeError> {
    let mut out = Vec::new();
    for token in raw.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let permission = Permission::parse(token).ok_or_else(|| {
            ServeError::invalid(
                variable,
                format!("`{token}` is not one of infer, propose, validate, promote, revoke, admin"),
            )
        })?;
        if !out.contains(&permission) {
            out.push(permission);
        }
    }
    if out.is_empty() {
        return Err(ServeError::invalid(variable, "must not be empty"));
    }
    Ok(out)
}

fn parse_tenant_list(raw: &str) -> Result<Vec<String>, ServeError> {
    let mut out = Vec::new();
    for tenant in raw.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        if tenant.len() > 96
            || !tenant
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(ServeError::invalid(
                "ALR_TRUSTED_TENANTS",
                format!("`{tenant}` is not a valid tenant identifier"),
            ));
        }
        if !out.contains(&tenant.to_string()) {
            out.push(tenant.to_string());
        }
    }
    Ok(out)
}

fn parse_principals_json(text: &str) -> Result<Vec<PrincipalConfig>, ServeError> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| {
        ServeError::invalid("ALR_PRINCIPALS", format!("file is not valid JSON: {e}"))
    })?;
    let raw = match value {
        serde_json::Value::Array(items) => serde_json::Value::Array(items),
        serde_json::Value::Object(mut map) => map.remove("principals").ok_or_else(|| {
            ServeError::invalid(
                "ALR_PRINCIPALS",
                "object form must contain a `principals` array",
            )
        })?,
        _ => {
            return Err(ServeError::invalid(
                "ALR_PRINCIPALS",
                "must be a JSON array or an object with `principals`",
            ))
        }
    };
    let principals: Vec<PrincipalConfig> = serde_json::from_value(raw).map_err(|e| {
        ServeError::invalid("ALR_PRINCIPALS", format!("invalid principal entry: {e}"))
    })?;
    if principals.is_empty() {
        return Err(ServeError::invalid(
            "ALR_PRINCIPALS",
            "must declare at least one principal",
        ));
    }
    Ok(principals)
}

fn parse_duration_ms(variable: &str, raw: &str) -> Result<u64, ServeError> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if let Some(value) = trimmed.strip_suffix("ms") {
        return parse_u64(variable, value);
    }
    if let Some(value) = trimmed.strip_suffix('s') {
        return Ok(parse_u64(variable, value)? * 1000);
    }
    parse_u64(variable, &trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        move |key| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    #[test]
    fn defaults_are_loopback_and_unauthenticated_is_allowed() {
        let cfg = ServeConfig::from_lookup(lookup(&[])).expect("defaults");
        assert!(cfg.bind_host.is_loopback());
        assert_eq!(cfg.port, DEFAULT_PORT);
        assert!(!cfg.requires_auth());
        assert_eq!(cfg.execution_profile, DecisionBudgetProfile::Balanced);
    }

    #[test]
    fn every_variable_is_parsed_and_validated() {
        let cfg = ServeConfig::from_lookup(lookup(&[
            ("ALR_BIND_HOST", "127.0.0.1"),
            ("ALR_PORT", "4321"),
            ("ALR_API_KEY", "0123456789abcdef-test-key"),
            ("ALR_DATA_DIR", "target/alr-serve-test"),
            ("ALR_LOG_LEVEL", "debug"),
            ("ALR_MAX_CONCURRENT_REQUESTS", "64"),
            ("ALR_REQUEST_TIMEOUT", "1500ms"),
            ("ALR_MAX_BODY_BYTES", "2048"),
            ("ALR_EXECUTION_PROFILE", "high_assurance"),
            ("ALR_CACHE_MAX_BYTES", "131072"),
            ("ALR_KNOWLEDGE_MAX_BYTES", "2097152"),
            ("ALR_TENANT", "tenant_a"),
            ("ALR_ENGINE_VERSION", "alr-semantic-v4"),
            ("ALR_MIN_PROMOTION_ACCURACY", "0.9"),
        ]))
        .expect("valid config");
        assert_eq!(cfg.port, 4321);
        assert_eq!(cfg.max_concurrent_requests, 64);
        assert_eq!(cfg.request_timeout, Duration::from_millis(1500));
        assert_eq!(cfg.execution_profile, DecisionBudgetProfile::HighAssurance);
        assert_eq!(cfg.tenant, "tenant_a");
        assert!((cfg.min_promotion_accuracy - 0.9).abs() < 1e-6);
        assert!(cfg.requires_auth());
    }

    #[test]
    fn invalid_values_are_rejected_instead_of_silently_defaulted() {
        for (key, value) in [
            ("ALR_PORT", "0"),
            ("ALR_PORT", "not-a-port"),
            ("ALR_MAX_CONCURRENT_REQUESTS", "0"),
            ("ALR_REQUEST_TIMEOUT", "-5"),
            ("ALR_MAX_BODY_BYTES", "10"),
            ("ALR_EXECUTION_PROFILE", "turbo"),
            ("ALR_LOG_LEVEL", "verbose"),
            ("ALR_API_KEY", "short"),
            ("ALR_TENANT", "bad tenant!"),
            ("ALR_MIN_PROMOTION_ACCURACY", "0.2"),
        ] {
            let err = ServeConfig::from_lookup(lookup(&[(key, value)]))
                .unwrap_err()
                .to_string();
            assert!(
                err.contains(key),
                "error for {key}={value} must name the variable, got: {err}"
            );
        }
    }

    #[test]
    fn remote_bind_without_api_key_is_refused() {
        let err = ServeConfig::from_lookup(lookup(&[("ALR_BIND_HOST", "0.0.0.0")]))
            .unwrap_err()
            .to_string();
        assert!(err.contains("ALR_BIND_HOST"), "{err}");
        assert!(err.contains("ALR_API_KEY"), "{err}");

        let cfg = ServeConfig::from_lookup(lookup(&[
            ("ALR_BIND_HOST", "0.0.0.0"),
            ("ALR_ALLOW_INSECURE_REMOTE", "true"),
        ]))
        .expect("explicit override");
        assert!(!cfg.bind_host.is_loopback());

        ServeConfig::from_lookup(lookup(&[
            ("ALR_BIND_HOST", "0.0.0.0"),
            ("ALR_API_KEY", "0123456789abcdef-test-key"),
        ]))
        .expect("remote bind with a key is allowed");
    }

    #[test]
    fn summary_never_contains_the_key() {
        let cfg =
            ServeConfig::from_lookup(lookup(&[("ALR_API_KEY", "super-secret-key-value-123")]))
                .expect("config");
        let summary = cfg.redacted_summary().to_string();
        assert!(!summary.contains("super-secret-key-value-123"));
        assert!(summary.contains("redacted"));
    }
}
