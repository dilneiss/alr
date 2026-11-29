//! Teacher adapters and the governed consultation service.
//!
//! Three providers exist, and only one of them is enabled by default:
//!
//! * `local_reference` — a real, supervised local teacher over a labelled
//!   reference corpus (sparse cosine over class centroids plus nearest-example
//!   support). It performs actual computation, needs no credentials and runs
//!   offline. This is the teacher the V8.5 experiments execute.
//! * `openai_compatible` — an external HTTP provider, compiled only with the
//!   `teacher-http` feature. Disabled by default and additionally gated by
//!   `ALR_TEACHER_ALLOW_EXTERNAL`; no paid call is ever made implicitly.
//! * `fault_injection` — a deterministic failure provider used to test timeouts,
//!   invalid schemas and budget exhaustion. It is never accepted as evidence of
//!   real learning; the service marks its output as `test_only`.
//!
//! The service enforces identity, tenant authorization, decision capability,
//! data-disclosure policy, budgets, retries and reliability accounting before a
//! single teacher reply is stored. Teacher replies remain untrusted candidate
//! data: they are recorded as observations, never served as decisions.

use alr_models::classifiers::SparseVectorizer;
use alr_models::knowledge_artifact::sha256_hex;
use alr_models::teacher::{
    DecisionKind, KnowledgeTeacher, ReliabilityScope, SupervisionSource, TeacherBudgetConfig,
    TeacherCapabilities, TeacherError, TeacherEvidence, TeacherGovernor, TeacherIdentity,
    TeacherProposal, TeacherReliability, TeacherReliabilityRegistry, TeacherRequest,
    VerificationOutcome,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// Provider name of the offline supervised teacher.
pub const PROVIDER_LOCAL_REFERENCE: &str = "local_reference";
/// Provider name of the external HTTP teacher.
pub const PROVIDER_OPENAI_COMPATIBLE: &str = "openai_compatible";
/// Provider name of the failure-injection teacher (tests only).
pub const PROVIDER_FAULT_INJECTION: &str = "fault_injection";

/// One labelled reference example the local teacher is allowed to use.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReferenceExample {
    pub text: String,
    pub label: String,
}

/// Load a reference corpus from JSONL (`{"text":..., "label":...}`).
pub fn load_reference_corpus(path: &Path) -> Result<Vec<ReferenceExample>, TeacherError> {
    let raw = std::fs::read_to_string(path)
        .map_err(|error| TeacherError::Unavailable(format!("{}: {error}", path.display())))?;
    let mut examples = Vec::new();
    for (index, line) in raw.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line).map_err(|error| {
            TeacherError::InvalidResponse(format!(
                "reference corpus row {} is not JSON: {error}",
                index + 1
            ))
        })?;
        let text = value
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_string();
        let label = value
            .get("label")
            .or_else(|| value.get("intent"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_string();
        if text.is_empty() || label.is_empty() {
            continue;
        }
        examples.push(ReferenceExample { text, label });
    }
    if examples.is_empty() {
        return Err(TeacherError::Unavailable(format!(
            "reference corpus {} contains no usable rows",
            path.display()
        )));
    }
    Ok(examples)
}

struct Centroid {
    label: String,
    features: Vec<(usize, f32)>,
    support: usize,
}

/// Offline supervised teacher. It is a genuine model over privileged labels, not
/// a fixture: the same corpus, query and code always produce the same proposal,
/// and its predictions can be audited against held-out gold labels.
pub struct ReferenceTeacher {
    identity: TeacherIdentity,
    vectorizer: SparseVectorizer,
    centroids: Vec<Centroid>,
    examples: Vec<ReferenceExample>,
    example_vectors: Vec<Vec<(usize, f32)>>,
    local: bool,
}

impl ReferenceTeacher {
    pub fn new(
        corpus: &[ReferenceExample],
        provider: &str,
        revision: &str,
        configuration: &str,
    ) -> Result<Self, TeacherError> {
        if corpus.is_empty() {
            return Err(TeacherError::Unavailable(
                "reference corpus is empty".to_string(),
            ));
        }
        let texts: Vec<&str> = corpus.iter().map(|example| example.text.as_str()).collect();
        let vectorizer = SparseVectorizer::fit(&texts, Default::default());
        if vectorizer.vocab.is_empty() {
            return Err(TeacherError::Unavailable(
                "reference corpus produced no features".to_string(),
            ));
        }
        let mut example_vectors = Vec::with_capacity(corpus.len());
        let mut sums: std::collections::BTreeMap<String, (Vec<f32>, usize)> =
            std::collections::BTreeMap::new();
        for example in corpus {
            let mut vector = vectorizer.transform(&example.text);
            normalize(&mut vector);
            example_vectors.push(vector.clone());
            let entry = sums
                .entry(example.label.clone())
                .or_insert_with(|| (vec![0.0f32; vectorizer.vocab.len()], 0));
            for (feature, value) in vector {
                entry.0[feature] += value;
            }
            entry.1 += 1;
        }
        let mut centroids = Vec::new();
        for (label, (mut sum, support)) in sums {
            normalize_dense(&mut sum);
            let features: Vec<(usize, f32)> = sum
                .into_iter()
                .enumerate()
                .filter(|(_, value)| value.abs() > 1e-6)
                .collect();
            if features.is_empty() {
                continue;
            }
            centroids.push(Centroid {
                label,
                features,
                support,
            });
        }
        if centroids.len() < 2 {
            return Err(TeacherError::Unavailable(
                "reference corpus needs at least two labels".to_string(),
            ));
        }
        centroids.sort_by(|a, b| a.label.cmp(&b.label));
        Ok(Self {
            identity: TeacherIdentity::new(
                provider,
                "local-reference-knn",
                revision,
                configuration,
            ),
            vectorizer,
            centroids,
            examples: corpus.to_vec(),
            example_vectors,
            local: true,
        })
    }

    pub fn labels(&self) -> Vec<String> {
        self.centroids
            .iter()
            .map(|centroid| centroid.label.clone())
            .collect()
    }

    fn scores(&self, text: &str, candidates: &[String]) -> Vec<(String, f64)> {
        let mut query = self.vectorizer.transform(text);
        normalize(&mut query);
        let allowed: Option<BTreeSet<&str>> = if candidates.is_empty() {
            None
        } else {
            Some(candidates.iter().map(|value| value.as_str()).collect())
        };
        let mut scores: Vec<(String, f64)> = self
            .centroids
            .iter()
            .filter(|centroid| {
                allowed
                    .as_ref()
                    .is_none_or(|set| set.contains(centroid.label.as_str()))
            })
            .map(|centroid| {
                let score = dot(&query, &centroid.features);
                (centroid.label.clone(), score)
            })
            .collect();
        scores.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        scores
    }

    fn nearest_examples(&self, text: &str, label: &str, count: usize) -> Vec<String> {
        let mut query = self.vectorizer.transform(text);
        normalize(&mut query);
        let mut hits: Vec<(f64, usize)> = self
            .examples
            .iter()
            .enumerate()
            .filter(|(_, example)| example.label == label)
            .map(|(index, _)| (dot(&query, &self.example_vectors[index]), index))
            .collect();
        hits.sort_by(|a, b| b.0.total_cmp(&a.0));
        hits.into_iter()
            .take(count)
            .map(|(_, index)| {
                format!(
                    "reference:{}",
                    &sha256_hex(self.examples[index].text.as_bytes())[..12]
                )
            })
            .collect()
    }
}

impl KnowledgeTeacher for ReferenceTeacher {
    fn identity(&self) -> TeacherIdentity {
        self.identity.clone()
    }

    fn capabilities(&self) -> TeacherCapabilities {
        TeacherCapabilities {
            kinds: [
                DecisionKind::Choice,
                DecisionKind::UnknownIntent,
                DecisionKind::SemanticCompatibility,
            ]
            .into_iter()
            .collect(),
            calibrated_confidence: false,
            local: self.local,
            max_batch: 1,
        }
    }

    fn evaluate(&self, request: &TeacherRequest) -> Result<TeacherEvidence, TeacherError> {
        request.validate()?;
        if request.text.trim().is_empty() {
            return Err(TeacherError::InvalidResponse("empty request".to_string()));
        }
        let started = Instant::now();
        let scores = self.scores(&request.text, &request.candidates);
        if scores.is_empty() {
            return Err(TeacherError::Unsupported(
                "no candidate label overlaps the reference corpus".to_string(),
            ));
        }
        let best = scores[0].1;
        // A low absolute similarity means "not in my reference distribution";
        // the teacher abstains instead of proposing an arbitrary class.
        let proposal = if best < 0.08 {
            TeacherProposal::unknown("no reference label is close enough to the request")
        } else {
            let label = scores[0].0.clone();
            let second = scores.get(1).map(|(_, score)| *score).unwrap_or(0.0);
            let uncertainty = (1.0 - (best - second)).clamp(0.0, 1.0);
            TeacherProposal {
                label: Some(label.clone()),
                confidence: None,
                ranking: scores.into_iter().take(5).collect(),
                uncertainty: Some(uncertainty),
                supporting_evidence: {
                    let mut evidence = self.nearest_examples(&request.text, &label, 3);
                    let support = self
                        .centroids
                        .iter()
                        .find(|centroid| centroid.label == label)
                        .map(|centroid| centroid.support)
                        .unwrap_or(0);
                    evidence.push(format!("centroid_support:{label}:{support}"));
                    evidence
                },
            }
        };
        Ok(TeacherEvidence::new(
            self.identity.clone(),
            request,
            proposal,
            false,
            SupervisionSource::RealTeacher,
            started.elapsed().as_micros() as u64,
            None,
        ))
    }
}

/// Deterministic failure provider used to test failure handling. Its identity is
/// marked `test_only`, so its evidence can never be mistaken for real learning.
pub struct FaultInjectionTeacher {
    identity: TeacherIdentity,
    mode: &'static str,
}

impl FaultInjectionTeacher {
    pub fn new(mode: &'static str) -> Self {
        Self {
            identity: TeacherIdentity::new(
                PROVIDER_FAULT_INJECTION,
                "fault-injection",
                "test_only",
                mode,
            ),
            mode,
        }
    }
}

impl KnowledgeTeacher for FaultInjectionTeacher {
    fn identity(&self) -> TeacherIdentity {
        self.identity.clone()
    }

    fn capabilities(&self) -> TeacherCapabilities {
        TeacherCapabilities::simple(&[DecisionKind::Choice, DecisionKind::UnknownIntent], true)
    }

    fn evaluate(&self, request: &TeacherRequest) -> Result<TeacherEvidence, TeacherError> {
        match self.mode {
            "timeout" => Err(TeacherError::Timeout(5_000)),
            "unavailable" => Err(TeacherError::Unavailable("provider offline".to_string())),
            "invalid_confidence" => Ok(TeacherEvidence::new(
                self.identity.clone(),
                request,
                TeacherProposal {
                    label: request.candidates.first().cloned(),
                    confidence: Some(1.7),
                    ranking: Vec::new(),
                    uncertainty: None,
                    supporting_evidence: Vec::new(),
                },
                false,
                SupervisionSource::UnverifiedObservation,
                1,
                None,
            )),
            "unsupported_label" => Ok(TeacherEvidence::new(
                self.identity.clone(),
                request,
                TeacherProposal {
                    label: Some("__not_a_known_intent".to_string()),
                    confidence: None,
                    ranking: vec![("__not_a_known_intent".to_string(), 1.0)],
                    uncertainty: None,
                    supporting_evidence: Vec::new(),
                },
                false,
                SupervisionSource::UnverifiedObservation,
                1,
                None,
            )),
            _ => Err(TeacherError::InvalidResponse(format!(
                "unknown fault mode `{}`",
                self.mode
            ))),
        }
    }
}

fn normalize(vector: &mut [(usize, f32)]) {
    let norm = vector
        .iter()
        .map(|(_, value)| (*value as f64) * (*value as f64))
        .sum::<f64>()
        .sqrt();
    if norm > 0.0 {
        for (_, value) in vector.iter_mut() {
            *value = (*value as f64 / norm) as f32;
        }
    }
}

fn normalize_dense(vector: &mut [f32]) {
    let norm = vector
        .iter()
        .map(|value| (*value as f64) * (*value as f64))
        .sum::<f64>()
        .sqrt();
    if norm > 0.0 {
        for value in vector.iter_mut() {
            *value = (*value as f64 / norm) as f32;
        }
    }
}

fn dot(query: &[(usize, f32)], features: &[(usize, f32)]) -> f64 {
    let mut map: std::collections::HashMap<usize, f32> =
        std::collections::HashMap::with_capacity(features.len());
    for (feature, value) in features {
        map.insert(*feature, *value);
    }
    query
        .iter()
        .filter_map(|(feature, value)| {
            map.get(feature)
                .map(|other| (*value as f64) * (*other as f64))
        })
        .sum()
}

/// Redact obvious personal data before a text can leave the process. This is a
/// conservative masker, not a guarantee: external disclosure still requires an
/// explicit operator policy.
pub fn redact_sensitive(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut digits = 0usize;
    let mut buffer = String::new();
    let flush = |buffer: &mut String, out: &mut String| {
        if !buffer.is_empty() {
            if buffer.len() >= 9 && buffer.chars().all(|c| c.is_ascii_digit()) {
                out.push_str("[REDACTED_NUMBER]");
            } else if buffer.contains('@') && buffer.contains('.') {
                out.push_str("[REDACTED_EMAIL]");
            } else {
                out.push_str(buffer);
            }
            buffer.clear();
        }
    };
    for character in text.chars() {
        if character.is_alphanumeric() || matches!(character, '@' | '.' | '-' | '_' | '+') {
            if character.is_ascii_digit() {
                digits += 1;
            }
            buffer.push(character);
        } else {
            if digits >= 9 {
                buffer.clear();
                out.push_str("[REDACTED_NUMBER]");
            } else {
                flush(&mut buffer, &mut out);
            }
            digits = 0;
            out.push(character);
        }
    }
    if digits >= 9 {
        buffer.clear();
        out.push_str("[REDACTED_NUMBER]");
    } else {
        flush(&mut buffer, &mut out);
    }
    out
}

/// Resolved teacher configuration. Everything external is opt-in.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeacherConfig {
    pub enabled: bool,
    pub provider: String,
    pub reference_corpus: Option<PathBuf>,
    pub revision: String,
    pub allow_external: bool,
    pub allowed_tenants: Vec<String>,
    pub budget: TeacherBudgetConfig,
    /// Domain tag attached to observations when the caller does not supply one.
    pub default_domain: String,
}

impl Default for TeacherConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "none".to_string(),
            reference_corpus: None,
            revision: "v8.5".to_string(),
            allow_external: false,
            allowed_tenants: Vec::new(),
            budget: TeacherBudgetConfig::default(),
            default_domain: "default".to_string(),
        }
    }
}

impl TeacherConfig {
    /// Resolve teacher policy from the process environment (or a test lookup).
    pub fn from_lookup<F>(lookup: &F) -> Result<Self, String>
    where
        F: Fn(&str) -> Option<String>,
    {
        let mut config = Self::default();
        if let Some(raw) = lookup("ALR_TEACHER") {
            config.enabled = match raw.trim().to_ascii_lowercase().as_str() {
                "1" | "true" | "on" | "yes" => true,
                "0" | "false" | "off" | "no" => false,
                other => return Err(format!("ALR_TEACHER must be a boolean, got `{other}`")),
            };
        }
        if let Some(raw) = lookup("ALR_TEACHER_PROVIDER") {
            config.provider = raw.trim().to_ascii_lowercase();
        }
        if let Some(raw) = lookup("ALR_TEACHER_CORPUS") {
            let path = raw.trim();
            if path.is_empty() {
                return Err("ALR_TEACHER_CORPUS must not be empty".to_string());
            }
            config.reference_corpus = Some(PathBuf::from(path));
        }
        if let Some(raw) = lookup("ALR_TEACHER_REVISION") {
            config.revision = raw.trim().to_string();
        }
        if let Some(raw) = lookup("ALR_TEACHER_ALLOW_EXTERNAL") {
            config.allow_external = matches!(
                raw.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "on" | "yes"
            );
        }
        if let Some(raw) = lookup("ALR_TEACHER_TENANTS") {
            config.allowed_tenants = raw
                .split(',')
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .collect();
        }
        if let Some(raw) = lookup("ALR_TEACHER_MAX_CALLS_PER_REQUEST") {
            config.budget.max_calls_per_request = raw
                .trim()
                .parse()
                .map_err(|_| "ALR_TEACHER_MAX_CALLS_PER_REQUEST must be an integer".to_string())?;
        }
        if let Some(raw) = lookup("ALR_TEACHER_MAX_CALLS_PER_TENANT") {
            config.budget.max_calls_per_tenant = raw
                .trim()
                .parse()
                .map_err(|_| "ALR_TEACHER_MAX_CALLS_PER_TENANT must be an integer".to_string())?;
        }
        if let Some(raw) = lookup("ALR_TEACHER_MAX_CALLS_PER_DAY") {
            config.budget.max_calls_per_day = raw
                .trim()
                .parse()
                .map_err(|_| "ALR_TEACHER_MAX_CALLS_PER_DAY must be an integer".to_string())?;
        }
        if let Some(raw) = lookup("ALR_TEACHER_MAX_CALLS_PER_MONTH") {
            config.budget.max_calls_per_month = raw
                .trim()
                .parse()
                .map_err(|_| "ALR_TEACHER_MAX_CALLS_PER_MONTH must be an integer".to_string())?;
        }
        if let Some(raw) = lookup("ALR_TEACHER_MAX_CONCURRENT") {
            config.budget.max_concurrent = raw
                .trim()
                .parse()
                .map_err(|_| "ALR_TEACHER_MAX_CONCURRENT must be an integer".to_string())?;
        }
        if let Some(raw) = lookup("ALR_TEACHER_TIMEOUT_MS") {
            config.budget.timeout_ms = raw
                .trim()
                .parse()
                .map_err(|_| "ALR_TEACHER_TIMEOUT_MS must be an integer".to_string())?;
        }
        if let Some(raw) = lookup("ALR_TEACHER_MAX_RETRIES") {
            config.budget.max_retries = raw
                .trim()
                .parse()
                .map_err(|_| "ALR_TEACHER_MAX_RETRIES must be an integer".to_string())?;
        }
        if let Some(raw) = lookup("ALR_TEACHER_MAX_COST_MICROS") {
            config.budget.max_cost_micros = raw
                .trim()
                .parse()
                .map_err(|_| "ALR_TEACHER_MAX_COST_MICROS must be an integer".to_string())?;
        }
        if let Some(raw) = lookup("ALR_TEACHER_MAX_QUEUE") {
            config.budget.max_queue = raw
                .trim()
                .parse()
                .map_err(|_| "ALR_TEACHER_MAX_QUEUE must be an integer".to_string())?;
        }
        config.budget.validate().map_err(|e| e.to_string())?;
        Ok(config)
    }
}

/// Governed teacher service.
pub struct TeacherService {
    config: TeacherConfig,
    teacher: Option<Box<dyn KnowledgeTeacher>>,
    identity: Option<TeacherIdentity>,
    capabilities: Option<TeacherCapabilities>,
    governor: TeacherGovernor,
    reliability: TeacherReliabilityRegistry,
    audit: Mutex<Vec<Value>>,
    requests: std::sync::atomic::AtomicU64,
    failures: std::sync::atomic::AtomicU64,
    unavailable_reason: Option<String>,
}

impl TeacherService {
    pub fn open(config: TeacherConfig) -> Self {
        config.budget.validate().ok();
        let governor = TeacherGovernor::new(config.budget.clone());
        let mut audit = vec![json!({
            "at": alr_models::knowledge_artifact::now_iso8601(),
            "action": "teacher_config",
            "provider": config.provider,
            "enabled": config.enabled,
            "allow_external": config.allow_external,
            "tenants": config.allowed_tenants,
        })];
        let mut teacher: Option<Box<dyn KnowledgeTeacher>> = None;
        let mut unavailable_reason = None;
        if config.enabled {
            match config.provider.as_str() {
                PROVIDER_LOCAL_REFERENCE => match &config.reference_corpus {
                    Some(path) => match load_reference_corpus(path) {
                        Ok(corpus) => {
                            let configuration = format!(
                                "corpus={} rows={} revision={}",
                                path.display(),
                                corpus.len(),
                                config.revision
                            );
                            match ReferenceTeacher::new(
                                &corpus,
                                PROVIDER_LOCAL_REFERENCE,
                                &config.revision,
                                &configuration,
                            ) {
                                Ok(reference) => teacher = Some(Box::new(reference)),
                                Err(error) => unavailable_reason = Some(error.to_string()),
                            }
                        }
                        Err(error) => unavailable_reason = Some(error.to_string()),
                    },
                    None => {
                        unavailable_reason =
                            Some("ALR_TEACHER_CORPUS is not configured".to_string())
                    }
                },
                PROVIDER_FAULT_INJECTION => {
                    teacher = Some(Box::new(FaultInjectionTeacher::new("timeout")));
                    unavailable_reason =
                        Some("fault_injection is a test provider and never evidence".to_string());
                }
                PROVIDER_OPENAI_COMPATIBLE => {
                    #[cfg(feature = "teacher-http")]
                    {
                        match crate::teacher_http::OpenAiCompatibleTeacher::from_env() {
                            Ok(external) => teacher = Some(Box::new(external)),
                            Err(error) => unavailable_reason = Some(error.to_string()),
                        }
                    }
                    #[cfg(not(feature = "teacher-http"))]
                    {
                        unavailable_reason = Some(
                            "external teacher support requires the `teacher-http` build feature"
                                .to_string(),
                        );
                    }
                }
                "none" => {}
                other => unavailable_reason = Some(format!("unknown teacher provider `{other}`")),
            }
        }
        if let Some(reason) = &unavailable_reason {
            audit.push(json!({
                "at": alr_models::knowledge_artifact::now_iso8601(),
                "action": "teacher_unavailable",
                "reason": reason,
            }));
        }
        let identity = teacher.as_ref().map(|teacher| teacher.identity());
        let capabilities = teacher.as_ref().map(|teacher| teacher.capabilities());
        Self {
            config,
            teacher,
            identity,
            capabilities,
            governor,
            reliability: TeacherReliabilityRegistry::default(),
            audit: Mutex::new(audit),
            requests: std::sync::atomic::AtomicU64::new(0),
            failures: std::sync::atomic::AtomicU64::new(0),
            unavailable_reason,
        }
    }

    pub fn enabled(&self) -> bool {
        self.config.enabled && self.teacher.is_some()
    }

    pub fn provider(&self) -> &str {
        &self.config.provider
    }

    pub fn identity(&self) -> Option<&TeacherIdentity> {
        self.identity.as_ref()
    }

    pub fn capabilities(&self) -> Option<&TeacherCapabilities> {
        self.capabilities.as_ref()
    }

    pub fn allow_external(&self) -> bool {
        self.config.allow_external
    }

    pub fn budget(&self) -> &TeacherBudgetConfig {
        &self.config.budget
    }

    pub fn reliability(&self) -> &TeacherReliabilityRegistry {
        &self.reliability
    }

    pub fn reliability_snapshot(&self) -> Vec<TeacherReliability> {
        self.reliability.snapshot_all()
    }

    pub fn is_tenant_allowed(&self, tenant: &str) -> bool {
        self.config.allowed_tenants.is_empty()
            || self
                .config
                .allowed_tenants
                .iter()
                .any(|allowed| allowed == tenant)
    }

    /// Whether this teacher may be consulted for a tenant and decision kind.
    pub fn authorize(
        &self,
        tenant: &str,
        domain: &str,
        decision: DecisionKind,
        external: bool,
    ) -> Result<(), TeacherError> {
        if !self.config.enabled || self.config.provider == "none" {
            return Err(TeacherError::Unauthorized(
                "teacher consultation is disabled".to_string(),
            ));
        }
        let Some(teacher) = &self.teacher else {
            return Err(TeacherError::Unavailable(
                self.unavailable_reason
                    .clone()
                    .unwrap_or_else(|| "no teacher provider is configured".to_string()),
            ));
        };
        if !self.is_tenant_allowed(tenant) {
            return Err(TeacherError::Unauthorized(format!(
                "tenant `{tenant}` is not permitted to use the configured teacher"
            )));
        }
        let capabilities = teacher.capabilities();
        if !capabilities.supports(decision) {
            return Err(TeacherError::Unsupported(format!(
                "the configured teacher does not support `{}` supervision",
                decision.as_str()
            )));
        }
        if external && (!self.config.allow_external || capabilities.local) {
            return Err(TeacherError::Unauthorized(
                "external disclosure is not permitted by the configured policy".to_string(),
            ));
        }
        let _ = domain;
        Ok(())
    }

    /// Consult the teacher under policy, budget and retry controls.
    #[allow(clippy::too_many_arguments)]
    pub fn consult(
        &self,
        tenant: &str,
        domain: &str,
        text: &str,
        candidates: &[String],
        decision: DecisionKind,
        external: bool,
        calls_in_request: u64,
    ) -> Result<TeacherEvidence, TeacherError> {
        self.authorize(tenant, domain, decision, external)?;
        let Some(teacher) = &self.teacher else {
            return Err(TeacherError::Unavailable("no provider".to_string()));
        };
        let disclosed = if external {
            redact_sensitive(text)
        } else {
            text.to_string()
        };
        let request =
            TeacherRequest::new(tenant, domain, &disclosed, candidates, decision, external);
        let mut attempts = 0;
        let max_attempts = self.config.budget.max_retries + 1;
        loop {
            attempts += 1;
            let lease = self
                .governor
                .acquire(tenant, &request.request_digest, calls_in_request)?;
            self.requests
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let result = teacher.evaluate(&request);
            drop(lease);
            match result {
                Ok(mut evidence) => {
                    if evidence.request_digest != request.request_digest {
                        evidence.request_digest = request.request_digest.clone();
                    }
                    if let Some(cost) = evidence.cost_micros {
                        self.governor.record_cost(cost);
                    }
                    if let Err(error) = evidence.validate() {
                        self.note_failure(tenant, domain, decision, &error);
                        return Err(error);
                    }
                    if evidence.proposal.label.is_none() {
                        let scope =
                            ReliabilityScope::new(&evidence.identity, tenant, domain, decision);
                        self.reliability
                            .record(&scope, VerificationOutcome::Abstained);
                    }
                    return Ok(evidence);
                }
                Err(error) => {
                    self.note_failure(tenant, domain, decision, &error);
                    if error.retryable()
                        && attempts < max_attempts
                        && !matches!(error, TeacherError::BudgetExhausted(_))
                    {
                        continue;
                    }
                    return Err(error);
                }
            }
        }
    }

    fn note_failure(
        &self,
        tenant: &str,
        domain: &str,
        decision: DecisionKind,
        error: &TeacherError,
    ) {
        self.failures
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(identity) = &self.identity {
            let scope = ReliabilityScope::new(identity, tenant, domain, decision);
            self.reliability.record_failure(&scope, error.kind());
        }
    }

    /// Record an independent verification outcome for the teacher's proposal.
    pub fn record_verification(&self, evidence: &TeacherEvidence, correct: bool) {
        let scope = ReliabilityScope::new(
            &evidence.identity,
            &evidence.tenant,
            &evidence.domain,
            evidence.decision,
        );
        self.reliability.record(
            &scope,
            if correct {
                VerificationOutcome::Correct
            } else {
                VerificationOutcome::Incorrect
            },
        );
    }

    pub fn record_disagreement(&self, evidence: &TeacherEvidence, agreed: bool) {
        let scope = ReliabilityScope::new(
            &evidence.identity,
            &evidence.tenant,
            &evidence.domain,
            evidence.decision,
        );
        self.reliability.record_disagreement(&scope, agreed);
    }

    pub fn audit(&self, limit: usize) -> Vec<Value> {
        let audit = self.audit.lock();
        let start = audit.len().saturating_sub(limit);
        audit[start..].to_vec()
    }

    pub fn status(&self) -> Value {
        json!({
            "enabled": self.enabled(),
            "configured": self.config.enabled,
            "provider": self.config.provider,
            "unavailable_reason": self.unavailable_reason,
            "identity": self.identity,
            "capabilities": self.capabilities,
            "allow_external": self.config.allow_external,
            "allowed_tenants": self.config.allowed_tenants,
            "requests": self.requests.load(std::sync::atomic::Ordering::Relaxed),
            "failures": self.failures.load(std::sync::atomic::Ordering::Relaxed),
            "budget": self.governor.snapshot(),
            "reliability": self.reliability_snapshot(),
            "audit": self.audit(8),
            "note": "teacher replies are untrusted candidate data and never authorize an action",
        })
    }
}

/// Tenant-level supervision policy used by the learning service.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeachingPolicy {
    pub allowed_tenants: Vec<String>,
    pub allow_external_disclosure: bool,
    pub redact_before_disclosure: bool,
}

impl TeachingPolicy {
    pub fn permits(&self, tenant: &str) -> bool {
        self.allowed_tenants.is_empty()
            || self.allowed_tenants.iter().any(|allowed| allowed == tenant)
    }
}

/// Convenience wrapper used by the cascade: consult only for real uncertainty,
/// and never for adversarial inputs already blocked by T1.
pub fn consultation_allowed(local_confidence: f64, threshold: f64) -> bool {
    local_confidence < threshold
}

/// Build the canonical teacher service from resolved configuration.
pub fn build_service(config: &TeacherConfig) -> Arc<TeacherService> {
    Arc::new(TeacherService::open(config.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corpus() -> Vec<ReferenceExample> {
        let mut examples = Vec::new();
        for index in 0..6 {
            examples.push(ReferenceExample {
                text: format!("my card was swallowed by the atm {index}"),
                label: "card_swallowed".to_string(),
            });
            examples.push(ReferenceExample {
                text: format!("the transfer never arrived on my account {index}"),
                label: "transfer_not_received".to_string(),
            });
            examples.push(ReferenceExample {
                text: format!("please cancel my subscription now {index}"),
                label: "cancel_subscription".to_string(),
            });
        }
        examples
    }

    fn service(provider: &str) -> TeacherService {
        TeacherService::open(TeacherConfig {
            enabled: true,
            provider: provider.to_string(),
            reference_corpus: None,
            ..Default::default()
        })
    }

    #[test]
    fn reference_teacher_proposes_the_right_label_without_inventing_confidence() {
        let teacher = ReferenceTeacher::new(&corpus(), "local_reference", "r1", "cfg").unwrap();
        let request = TeacherRequest::new(
            "t1",
            "banking",
            "the atm swallowed my card",
            &[
                "card_swallowed".to_string(),
                "transfer_not_received".to_string(),
                "cancel_subscription".to_string(),
            ],
            DecisionKind::Choice,
            false,
        );
        let evidence = teacher.evaluate(&request).unwrap();
        assert_eq!(evidence.proposal.label.as_deref(), Some("card_swallowed"));
        assert!(evidence.proposal.confidence.is_none());
        assert_eq!(evidence.calibrated_confidence(), None);
        assert!(evidence.validate().is_ok());
    }

    #[test]
    fn reference_teacher_abstains_on_unrelated_input() {
        let teacher = ReferenceTeacher::new(&corpus(), "local_reference", "r1", "cfg").unwrap();
        let request = TeacherRequest::new(
            "t1",
            "banking",
            "zzz qqq unrelated tokens xyzzy",
            &["card_swallowed".to_string()],
            DecisionKind::Choice,
            false,
        );
        let evidence = teacher.evaluate(&request).unwrap();
        assert!(evidence.proposal.label.is_none());
    }

    #[test]
    fn disabled_teacher_cannot_be_consulted() {
        let service = service("none");
        let error = service
            .consult("t1", "banking", "text", &[], DecisionKind::Choice, false, 0)
            .unwrap_err();
        assert!(matches!(error, TeacherError::Unauthorized(_)));
    }

    #[test]
    fn tenant_allowlist_is_enforced() {
        let service = TeacherService::open(TeacherConfig {
            enabled: true,
            provider: PROVIDER_FAULT_INJECTION.to_string(),
            allowed_tenants: vec!["trusted".to_string()],
            ..Default::default()
        });
        assert!(service
            .authorize("other", "d", DecisionKind::Choice, false)
            .is_err());
    }

    #[test]
    fn failure_injection_reports_failure_signatures() {
        let service = TeacherService::open(TeacherConfig {
            enabled: true,
            provider: PROVIDER_FAULT_INJECTION.to_string(),
            budget: TeacherBudgetConfig {
                max_retries: 0,
                ..Default::default()
            },
            ..Default::default()
        });
        let error = service
            .consult("t1", "banking", "text", &[], DecisionKind::Choice, false, 0)
            .unwrap_err();
        assert!(matches!(error, TeacherError::Timeout(_)));
        let status = service.status();
        assert_eq!(status["failures"], 1);
    }

    #[test]
    fn redaction_masks_long_numbers_and_emails() {
        let redacted = redact_sensitive("call me on 555123456789 or mail a@b.com now");
        assert!(redacted.contains("[REDACTED_NUMBER]"));
        assert!(redacted.contains("[REDACTED_EMAIL]"));
        assert!(!redacted.contains("555123456789"));
    }

    #[test]
    fn consultation_gate_requires_uncertainty() {
        assert!(consultation_allowed(0.2, 0.45));
        assert!(!consultation_allowed(0.9, 0.45));
    }

    #[test]
    fn external_disclosure_requires_explicit_permission() {
        let service = TeacherService::open(TeacherConfig {
            enabled: true,
            provider: PROVIDER_FAULT_INJECTION.to_string(),
            allow_external: false,
            ..Default::default()
        });
        let error = service
            .authorize("t1", "banking", DecisionKind::Choice, true)
            .unwrap_err();
        assert!(matches!(error, TeacherError::Unauthorized(_)));
    }
}
