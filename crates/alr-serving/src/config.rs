//! Validated serving configuration.
//!
//! Every variable is parsed and range-checked at startup. An invalid value is a
//! hard error with the variable name in it; nothing is silently replaced by a
//! default. Binding off loopback without an API key is refused unless
//! `ALR_ALLOW_INSECURE_REMOTE=true` is set explicitly.

use alr_models::decision_runtime::DecisionBudgetProfile;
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
    pub min_promotion_accuracy: f32,
    pub allow_insecure_remote: bool,
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            bind_host: "127.0.0.1".parse().expect("loopback literal"),
            port: DEFAULT_PORT,
            api_key: None,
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
            min_promotion_accuracy: 0.80,
            allow_insecure_remote: false,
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

        cfg.validate()?;
        Ok(cfg)
    }

    /// Cross-field validation. Called by [`Self::from_lookup`] and by `doctor`.
    pub fn validate(&self) -> Result<(), ServeError> {
        if !self.bind_host.is_loopback() && self.api_key.is_none() && !self.allow_insecure_remote {
            return Err(ServeError::invalid(
                "ALR_BIND_HOST",
                "refusing to bind outside loopback without ALR_API_KEY \
                 (set ALR_ALLOW_INSECURE_REMOTE=true to override explicitly)",
            ));
        }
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
        Ok(())
    }

    /// Socket address the server binds to.
    pub fn bind_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind_host, self.port)
    }

    /// `true` when an API key is configured.
    pub fn requires_auth(&self) -> bool {
        self.api_key.is_some()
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
