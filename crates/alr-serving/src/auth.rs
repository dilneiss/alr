//! Authentication, authorization and identity for the serving layer.
//!
//! Identity is **configured**, never claimed by a request:
//!
//! * `ALR_PRINCIPALS` declares one entry per principal — actor name, tenant,
//!   credential (`api_key` or `key_sha256`) and permissions.
//! * `ALR_API_KEY` remains a single-principal shortcut: one key, one fixed actor
//!   (`ALR_ACTOR`, default `operator`) and every permission. A single-key
//!   deployment therefore cannot pretend to have two people.
//! * `x-alr-actor` is **ignored** for key-authenticated requests. It is only read
//!   when a trusted reverse proxy proves itself with `ALR_TRUST_PROXY_SECRET`.
//! * `x-alr-tenant` must match the principal's tenant; a tenant needs its own
//!   process.
//!
//! Management routes require an authenticated principal holding the specific
//! permission for the operation, so proposing, validating, promoting, revoking
//! and administering are separable.

use crate::config::{Permission, PrincipalConfig, ServeConfig};
use axum::http::{header, HeaderMap};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// Header a trusted reverse proxy uses to prove it is the proxy.
pub const PROXY_SECRET_HEADER: &str = "x-alr-proxy-secret";
/// Header carrying the actor name; honoured only behind a trusted proxy.
pub const ACTOR_HEADER: &str = "x-alr-actor";
/// Header carrying the requested tenant; must equal the principal's tenant.
pub const TENANT_HEADER: &str = "x-alr-tenant";

/// What kind of identity holds a credential. Automated service identities must
/// be declared as such in configuration so an evaluation cannot be attributed to
/// a human who never authenticated (V8.6 SEC-V86-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrincipalKind {
    Human,
    Service,
}

impl PrincipalKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Service => "service",
        }
    }
}

/// How the request proved its identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrincipalSource {
    /// Matched an API key from the principal configuration.
    ApiKey,
    /// Verified trusted reverse proxy, identity headers accepted.
    TrustedProxy,
    /// No credentials are configured (loopback-open process).
    Anonymous,
}

/// Identity resolved for one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    /// Tenant this principal may act on.
    pub tenant: String,
    /// Actor identity used for governance (proposer / approver separation).
    pub actor: String,
    /// `true` when the request presented a valid credential.
    pub authenticated: bool,
    /// Permissions of this principal.
    pub permissions: BTreeSet<Permission>,
    /// Whether the credential belongs to a person or an automated service.
    pub kind: PrincipalKind,
    /// How identity was established.
    pub source: PrincipalSource,
}

impl Principal {
    pub fn has(&self, required: Permission) -> bool {
        self.permissions.iter().any(|held| held.implies(required))
    }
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

#[derive(Debug, Clone)]
enum KeyMaterial {
    Plain(String),
    Sha256(String),
}

#[derive(Debug, Clone)]
struct Credential {
    key: KeyMaterial,
    actor: String,
    tenant: String,
    permissions: BTreeSet<Permission>,
    kind: PrincipalKind,
}

#[derive(Debug, Clone)]
struct ProxyTrust {
    secret: String,
    tenants: Vec<String>,
    permissions: BTreeSet<Permission>,
}

/// Authentication and identity policy of one serving process.
#[derive(Debug, Clone)]
pub struct Auth {
    credentials: Vec<Credential>,
    tenant: String,
    proxy: Option<ProxyTrust>,
}

impl Auth {
    pub fn new(config: &ServeConfig) -> Self {
        let mut credentials = config
            .principals
            .iter()
            .map(credential_from_config)
            .collect::<Vec<_>>();
        // Programmatic configurations may set only `api_key`; derive the same
        // single fixed-actor principal the environment path builds.
        if credentials.is_empty() {
            if let Some(key) = &config.api_key {
                credentials.push(Credential {
                    key: KeyMaterial::Plain(key.clone()),
                    actor: "operator".to_string(),
                    tenant: config.tenant.clone(),
                    permissions: Permission::ALL.iter().copied().collect(),
                    kind: PrincipalKind::Human,
                });
            }
        }
        let proxy = config.trust_proxy_secret.as_ref().map(|secret| ProxyTrust {
            secret: secret.clone(),
            tenants: config.trusted_tenants.clone(),
            permissions: config.proxy_permissions.iter().copied().collect(),
        });
        Self {
            credentials,
            tenant: config.tenant.clone(),
            proxy,
        }
    }

    /// `true` when any credential is configured.
    pub fn requires_key(&self) -> bool {
        !self.credentials.is_empty() || self.proxy.is_some()
    }

    /// Actor this process would record for a single-key deployment.
    pub fn legacy_actor(&self) -> Option<&str> {
        self.credentials.first().map(|c| c.actor.as_str())
    }

    /// Kind of a configured actor, or `None` when the actor is not configured.
    /// Request bodies are never allowed to invent a validator identity; this is
    /// how the transport checks that a named validator really owns a credential.
    pub fn configured_kind(&self, actor: &str) -> Option<PrincipalKind> {
        self.credentials
            .iter()
            .find(|credential| credential.actor == actor)
            .map(|credential| credential.kind)
    }

    /// Tenant bound to a configured actor.
    pub fn configured_tenant(&self, actor: &str) -> Option<&str> {
        self.credentials
            .iter()
            .find(|credential| credential.actor == actor)
            .map(|credential| credential.tenant.as_str())
    }

    /// Permissions configured for an actor (empty when unknown).
    pub fn configured_permissions(&self, actor: &str) -> BTreeSet<Permission> {
        self.credentials
            .iter()
            .find(|credential| credential.actor == actor)
            .map(|credential| credential.permissions.clone())
            .unwrap_or_default()
    }

    /// Authenticate a decision/MCP request.
    pub fn authenticate(&self, headers: &HeaderMap) -> Result<Principal, AuthError> {
        if let Some(proxy) = &self.proxy {
            if let Some(presented) = header_str(headers, PROXY_SECRET_HEADER) {
                if !constant_time_eq(presented.trim().as_bytes(), proxy.secret.as_bytes()) {
                    return Err(AuthError::Unauthorized("invalid proxy secret".to_string()));
                }
                let actor = requested_actor(headers).ok_or_else(|| {
                    AuthError::Unauthorized(format!(
                        "trusted proxy requests must carry a valid `{ACTOR_HEADER}`"
                    ))
                })?;
                let tenant = match header_str(headers, TENANT_HEADER)
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
                {
                    Some(requested) if proxy.tenants.iter().any(|t| t == &requested) => requested,
                    Some(requested) => {
                        return Err(AuthError::Forbidden(format!(
                            "tenant `{requested}` is not in ALR_TRUSTED_TENANTS"
                        )))
                    }
                    None => self.tenant.clone(),
                };
                return Ok(Principal {
                    tenant,
                    actor,
                    authenticated: true,
                    permissions: proxy.permissions.clone(),
                    kind: PrincipalKind::Human,
                    source: PrincipalSource::TrustedProxy,
                });
            }
        }

        let Some(token) = presented_token(headers) else {
            if self.credentials.is_empty() {
                let tenant = self.resolve_tenant(headers, &self.tenant)?;
                return Ok(Principal {
                    tenant,
                    actor: "anonymous".to_string(),
                    authenticated: false,
                    permissions: BTreeSet::from([Permission::Infer]),
                    kind: PrincipalKind::Human,
                    source: PrincipalSource::Anonymous,
                });
            }
            return Err(AuthError::Unauthorized(
                "missing credentials: send `Authorization: Bearer <key>` or `x-api-key: <key>`"
                    .to_string(),
            ));
        };

        let credential = self
            .credentials
            .iter()
            .find(|credential| credential.matches(&token))
            .ok_or_else(|| AuthError::Unauthorized("invalid API key".to_string()))?;
        if credential.tenant != self.tenant {
            return Err(AuthError::Forbidden(format!(
                "principal `{}` belongs to tenant `{}` and cannot access process tenant `{}`",
                credential.actor, credential.tenant, self.tenant
            )));
        }
        let tenant = self.resolve_tenant(headers, &credential.tenant)?;
        Ok(Principal {
            tenant,
            actor: credential.actor.clone(),
            authenticated: true,
            permissions: credential.permissions.clone(),
            kind: credential.kind,
            source: PrincipalSource::ApiKey,
        })
    }

    /// Authenticate a knowledge-management request and require `permission`.
    pub fn require_management(
        &self,
        headers: &HeaderMap,
        permission: Permission,
    ) -> Result<Principal, AuthError> {
        let principal = self.authenticate(headers)?;
        if !principal.authenticated {
            return Err(AuthError::Forbidden(
                "knowledge management requires an authenticated principal; \
                 configure ALR_PRINCIPALS or ALR_API_KEY"
                    .to_string(),
            ));
        }
        if !principal.has(permission) {
            return Err(AuthError::Forbidden(format!(
                "principal `{}` lacks the `{}` permission",
                principal.actor,
                permission.as_str()
            )));
        }
        Ok(principal)
    }

    fn resolve_tenant(&self, headers: &HeaderMap, allowed: &str) -> Result<String, AuthError> {
        let requested = header_str(headers, TENANT_HEADER)
            .map(|raw| raw.trim().to_string())
            .filter(|raw| !raw.is_empty());
        match requested {
            Some(requested) if requested == allowed => Ok(allowed.to_string()),
            Some(requested) => Err(AuthError::Forbidden(format!(
                "tenant `{requested}` is not served by this principal (serving `{allowed}`)"
            ))),
            None => Ok(allowed.to_string()),
        }
    }
}

impl Credential {
    fn matches(&self, presented: &str) -> bool {
        match &self.key {
            KeyMaterial::Plain(expected) => {
                constant_time_eq(presented.as_bytes(), expected.as_bytes())
            }
            KeyMaterial::Sha256(expected) => {
                let digest = sha256_hex(presented.as_bytes());
                constant_time_eq(digest.as_bytes(), expected.as_bytes())
            }
        }
    }
}

fn credential_from_config(config: &PrincipalConfig) -> Credential {
    let key = match (&config.api_key, &config.key_sha256) {
        (Some(raw), _) => KeyMaterial::Plain(raw.clone()),
        (None, Some(digest)) => KeyMaterial::Sha256(digest.to_ascii_lowercase()),
        (None, None) => KeyMaterial::Plain(String::new()),
    };
    Credential {
        key,
        actor: config.actor.clone(),
        tenant: config.tenant.clone(),
        permissions: config.permissions.iter().copied().collect(),
        kind: if config.automated {
            PrincipalKind::Service
        } else {
            PrincipalKind::Human
        },
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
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
    let actor = header_str(headers, ACTOR_HEADER)?;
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
        TENANT_HEADER,
        ACTOR_HEADER,
        PROXY_SECRET_HEADER,
        "idempotency-key",
    ]
    .into_iter()
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    const KEY_A: &str = "tenant-a-key-alice-0001";
    const KEY_B: &str = "tenant-a-key-bob-0002";

    fn principals() -> Vec<PrincipalConfig> {
        vec![
            PrincipalConfig {
                actor: "alice".to_string(),
                tenant: "tenant_a".to_string(),
                api_key: Some(KEY_A.to_string()),
                key_sha256: None,
                permissions: vec![Permission::Propose, Permission::Infer],
                automated: false,
            },
            PrincipalConfig {
                actor: "bob".to_string(),
                tenant: "tenant_a".to_string(),
                api_key: None,
                key_sha256: Some(sha256_hex(KEY_B.as_bytes())),
                permissions: vec![Permission::Validate, Permission::Promote, Permission::Infer],
                automated: false,
            },
        ]
    }

    fn config_with(principals: Vec<PrincipalConfig>) -> ServeConfig {
        ServeConfig {
            api_key: None,
            principals,
            tenant: "tenant_a".to_string(),
            ..Default::default()
        }
    }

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
        let auth = Auth::new(&config_with(principals()));
        let p = auth
            .authenticate(&headers(&[("authorization", &format!("Bearer {KEY_A}"))]))
            .expect("bearer");
        assert!(p.authenticated);
        assert_eq!(p.actor, "alice");
        assert_eq!(p.tenant, "tenant_a");

        let p = auth
            .authenticate(&headers(&[("x-api-key", KEY_A)]))
            .expect("x-api-key");
        assert_eq!(p.actor, "alice");
    }

    #[test]
    fn sha256_credentials_are_accepted_without_storing_the_key() {
        let auth = Auth::new(&config_with(principals()));
        let p = auth
            .authenticate(&headers(&[("x-api-key", KEY_B)]))
            .expect("sha credential");
        assert_eq!(p.actor, "bob");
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
    fn actor_header_cannot_impersonate_another_principal() {
        let auth = Auth::new(&config_with(principals()));
        let p = auth
            .authenticate(&headers(&[("x-api-key", KEY_A), (ACTOR_HEADER, "bob")]))
            .expect("authenticated");
        assert_eq!(
            p.actor, "alice",
            "the actor must come from the credential, not the header"
        );
        assert!(!p.has(Permission::Promote), "alice may not promote");
    }

    #[test]
    fn single_key_mode_has_one_fixed_actor() {
        let auth = Auth::new(&config_with_key());
        let p = auth
            .require_management(
                &headers(&[
                    ("x-api-key", "0123456789abcdef-test-key"),
                    (ACTOR_HEADER, "someone-else"),
                ]),
                Permission::Propose,
            )
            .expect("management");
        assert_eq!(p.actor, "operator");
    }

    #[test]
    fn permissions_are_separated() {
        let auth = Auth::new(&config_with(principals()));
        let err = auth
            .require_management(&headers(&[("x-api-key", KEY_A)]), Permission::Promote)
            .unwrap_err();
        assert_eq!(err.status(), axum::http::StatusCode::FORBIDDEN);
        assert!(err.message().contains("promote"), "{}", err.message());

        let ok = auth
            .require_management(&headers(&[("x-api-key", KEY_B)]), Permission::Promote)
            .expect("bob promotes");
        assert_eq!(ok.actor, "bob");
    }

    #[test]
    fn management_is_refused_without_configured_credentials() {
        let cfg = ServeConfig::from_lookup(|_| None).expect("config");
        let auth = Auth::new(&cfg);
        let err = auth
            .require_management(&HeaderMap::new(), Permission::Propose)
            .unwrap_err();
        assert_eq!(err.status(), axum::http::StatusCode::FORBIDDEN);
    }

    #[test]
    fn cross_tenant_requests_are_forbidden() {
        let auth = Auth::new(&config_with(principals()));
        let err = auth
            .authenticate(&headers(&[
                ("x-api-key", KEY_A),
                ("x-alr-tenant", "tenant_b"),
            ]))
            .unwrap_err();
        assert_eq!(err.status(), axum::http::StatusCode::FORBIDDEN);
    }

    #[test]
    fn proxy_identity_requires_the_proxy_secret() {
        let mut cfg = config_with(principals());
        cfg.trust_proxy_secret = Some("proxy-secret-0123456789".to_string());
        cfg.trusted_tenants = vec!["tenant_a".to_string()];
        let auth = Auth::new(&cfg);

        // Without the secret, identity headers are ignored and no key means 401.
        assert!(matches!(
            auth.authenticate(&headers(&[(ACTOR_HEADER, "bob")])),
            Err(AuthError::Unauthorized(_))
        ));

        let p = auth
            .authenticate(&headers(&[
                (PROXY_SECRET_HEADER, "proxy-secret-0123456789"),
                (ACTOR_HEADER, "carol@gateway"),
                (TENANT_HEADER, "tenant_a"),
            ]))
            .expect("proxy principal");
        assert_eq!(p.actor, "carol@gateway");
        assert_eq!(p.source, PrincipalSource::TrustedProxy);

        assert!(matches!(
            auth.authenticate(&headers(&[
                (PROXY_SECRET_HEADER, "wrong-secret-0000000000"),
                (ACTOR_HEADER, "carol@gateway"),
            ])),
            Err(AuthError::Unauthorized(_))
        ));
        assert!(matches!(
            auth.authenticate(&headers(&[
                (PROXY_SECRET_HEADER, "proxy-secret-0123456789"),
                (ACTOR_HEADER, "carol@gateway"),
                (TENANT_HEADER, "tenant_z"),
            ])),
            Err(AuthError::Forbidden(_))
        ));
    }

    #[test]
    fn constant_time_comparison_is_correct() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
