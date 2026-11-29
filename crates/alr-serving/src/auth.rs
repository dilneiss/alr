//! Authentication, tenant resolution and actor identity for the serving layer.
//!
//! Rules enforced here (not in the handlers):
//! * When `ALR_API_KEY` is configured, every request on a decision, MCP or
//!   management route must present it as `Authorization: Bearer <key>` or
//!   `x-api-key: <key>`. Comparison is constant-time over the raw bytes.
//! * Knowledge management is **never** available unauthenticated. Promotion
//!   additionally requires an explicit actor identity so the governance layer can
//!   reject self-approval.
//! * A request may not choose a tenant other than the one this process serves.

use crate::config::ServeConfig;
use axum::http::{header, HeaderMap};
use std::collections::BTreeSet;

/// Identity resolved for one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    /// Tenant this process serves. Never taken from the request body.
    pub tenant: String,
    /// Actor identity used for governance (proposer / approver separation).
    pub actor: String,
    /// `true` when the request presented the configured API key.
    pub authenticated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    Unauthorized(String),
    Forbidden(String),
}

impl AuthError {
    pub fn status(&self) -> axum::http::StatusCode {
        match self {
            Self::Unauthorized(_) => axum::http::StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => axum::http::StatusCode::FORBIDDEN,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Unauthorized(m) | Self::Forbidden(m) => m,
        }
    }
}

/// Authentication and identity policy of one serving process.
#[derive(Debug, Clone)]
pub struct Auth {
    api_key: Option<String>,
    tenant: String,
}

impl Auth {
    pub fn new(config: &ServeConfig) -> Self {
        Self {
            api_key: config.api_key.clone(),
            tenant: config.tenant.clone(),
        }
    }

    /// `true` when a key is configured, i.e. the process is not loopback-open.
    pub fn requires_key(&self) -> bool {
        self.api_key.is_some()
    }

    /// Authenticate a decision/MCP request.
    pub fn authenticate(&self, headers: &HeaderMap) -> Result<Principal, AuthError> {
        let authenticated = match &self.api_key {
            Some(expected) => {
                let presented = presented_token(headers).ok_or_else(|| {
                    AuthError::Unauthorized(
                        "missing credentials: send `Authorization: Bearer <ALR_API_KEY>` \
                         or `x-api-key: <ALR_API_KEY>`"
                            .to_string(),
                    )
                })?;
                if !constant_time_eq(presented.as_bytes(), expected.as_bytes()) {
                    return Err(AuthError::Unauthorized("invalid API key".to_string()));
                }
                true
            }
            None => false,
        };

        Ok(Principal {
            tenant: self.resolve_tenant(headers)?,
            actor: requested_actor(headers).unwrap_or_else(|| "anonymous".to_string()),
            authenticated,
        })
    }

    /// Authenticate a knowledge-management request. A key must be configured and
    /// a valid one must be presented; the actor identity is mandatory.
    pub fn require_management(&self, headers: &HeaderMap) -> Result<Principal, AuthError> {
        if self.api_key.is_none() {
            return Err(AuthError::Forbidden(
                "knowledge management requires ALR_API_KEY to be configured; \
                 refusing to expose mutations on an unauthenticated process"
                    .to_string(),
            ));
        }
        let principal = self.authenticate(headers)?;
        if principal.actor == "anonymous" {
            return Err(AuthError::Forbidden(
                "knowledge management requires an actor identity in `x-alr-actor`".to_string(),
            ));
        }
        Ok(principal)
    }

    fn resolve_tenant(&self, headers: &HeaderMap) -> Result<String, AuthError> {
        let Some(raw) = header_str(headers, "x-alr-tenant") else {
            return Ok(self.tenant.clone());
        };
        let requested = raw.trim();
        if requested.is_empty() {
            return Ok(self.tenant.clone());
        }
        if requested != self.tenant {
            return Err(AuthError::Forbidden(format!(
                "tenant `{requested}` is not served by this process (serving `{}`)",
                self.tenant
            )));
        }
        Ok(self.tenant.clone())
    }
}

fn presented_token(headers: &HeaderMap) -> Option<String> {
    if let Some(value) = header_str(headers, header::AUTHORIZATION.as_str()) {
        let raw = value.trim();
        let token = raw.strip_prefix("Bearer ").unwrap_or(raw).trim();
        if !token.is_empty() {
            return Some(token.to_string());
        }
    }
    header_str(headers, "x-api-key").map(|v| v.trim().to_string())
}

pub fn header_str(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

fn requested_actor(headers: &HeaderMap) -> Option<String> {
    let actor = header_str(headers, "x-alr-actor")?;
    let trimmed = actor.trim();
    if trimmed.is_empty()
        || trimmed.len() > 96
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | ':'))
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// Constant-time byte comparison. Length differences short-circuit, which is
/// acceptable because key length is not secret.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Parsed `risk_class` values accepted on decision routes.
pub fn parse_risk(raw: &str) -> Option<alr_models::RiskClass> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "informational" => Some(alr_models::RiskClass::Informational),
        "reversible" => Some(alr_models::RiskClass::Reversible),
        "external_action" | "external-action" => Some(alr_models::RiskClass::ExternalAction),
        "sensitive" => Some(alr_models::RiskClass::Sensitive),
        "financial" => Some(alr_models::RiskClass::Financial),
        "irreversible" => Some(alr_models::RiskClass::Irreversible),
        _ => None,
    }
}

/// Deduplicated list of the header names this layer reads, used by docs/tests.
pub fn consumed_headers() -> BTreeSet<&'static str> {
    [
        "authorization",
        "x-api-key",
        "x-alr-tenant",
        "x-alr-actor",
        "idempotency-key",
    ]
    .into_iter()
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn config_with_key() -> ServeConfig {
        ServeConfig::from_lookup(|key| match key {
            "ALR_API_KEY" => Some("0123456789abcdef-test-key".to_string()),
            "ALR_TENANT" => Some("tenant_a".to_string()),
            _ => None,
        })
        .expect("config")
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, HeaderValue::from_str(value).unwrap());
        }
        map
    }

    #[test]
    fn bearer_and_x_api_key_are_both_accepted() {
        let auth = Auth::new(&config_with_key());
        let p = auth
            .authenticate(&headers(&[(
                "authorization",
                "Bearer 0123456789abcdef-test-key",
            )]))
            .expect("bearer");
        assert!(p.authenticated);
        assert_eq!(p.tenant, "tenant_a");

        let p = auth
            .authenticate(&headers(&[("x-api-key", "0123456789abcdef-test-key")]))
            .expect("x-api-key");
        assert!(p.authenticated);
    }

    #[test]
    fn missing_or_wrong_key_is_unauthorized() {
        let auth = Auth::new(&config_with_key());
        assert!(matches!(
            auth.authenticate(&HeaderMap::new()),
            Err(AuthError::Unauthorized(_))
        ));
        assert!(matches!(
            auth.authenticate(&headers(&[("authorization", "Bearer wrong-key-wrong-key")])),
            Err(AuthError::Unauthorized(_))
        ));
    }

    #[test]
    fn management_is_refused_without_configured_key() {
        let cfg = ServeConfig::from_lookup(|_| None).expect("config");
        let auth = Auth::new(&cfg);
        let err = auth
            .require_management(&headers(&[("x-alr-actor", "ops")]))
            .unwrap_err();
        assert_eq!(err.status(), axum::http::StatusCode::FORBIDDEN);
    }

    #[test]
    fn management_requires_an_actor() {
        let auth = Auth::new(&config_with_key());
        let err = auth
            .require_management(&headers(&[(
                "authorization",
                "Bearer 0123456789abcdef-test-key",
            )]))
            .unwrap_err();
        assert!(err.message().contains("x-alr-actor"), "{}", err.message());

        let p = auth
            .require_management(&headers(&[
                ("authorization", "Bearer 0123456789abcdef-test-key"),
                ("x-alr-actor", "reviewer@ops"),
            ]))
            .expect("management principal");
        assert_eq!(p.actor, "reviewer@ops");
    }

    #[test]
    fn cross_tenant_requests_are_forbidden() {
        let auth = Auth::new(&config_with_key());
        let err = auth
            .authenticate(&headers(&[
                ("authorization", "Bearer 0123456789abcdef-test-key"),
                ("x-alr-tenant", "tenant_b"),
            ]))
            .unwrap_err();
        assert_eq!(err.status(), axum::http::StatusCode::FORBIDDEN);
    }

    #[test]
    fn constant_time_comparison_is_correct() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
