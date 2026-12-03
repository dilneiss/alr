//! Canonical headless serving layer for the Autonomous Learning Runtime.
//!
//! This crate is the *transport* half of the runtime. It contains no second
//! intelligence implementation: every decision goes through
//! [`alr_models::jev_playground::JevTypedJudgeEngine`] and
//! [`alr_models::decision_runtime::UnifiedDecisionService`], and every learned
//! skill goes through [`alr_models::continuous_learning::ConcurrentSkillRegistry`].
//!
//! Layers:
//! * [`config`] — validated environment configuration (no silent fallbacks).
//! * [`auth`] — API-key authentication, tenant and actor resolution.
//! * [`security`] — body limits, rate limiting, bounded concurrency, timeouts.
//! * [`decision`] — one shared decision service per process (no per-request
//!   service/cache allocation).
//! * [`knowledge`] — governed knowledge lifecycle: propose, validate, promote,
//!   roll back, revoke, and incremental index publication.
//! * [`rest`] / [`mcp`] — the two transports over the same state.
//! * [`evidence`] — independent artifact evaluation and authenticated count bundles.
//! * [`cascade`] — the adaptive execution cascade used by the production routes.
//! * [`semantic`] — optional local encoder surface (feature `semantic`).
//! * [`server`] — process wiring, readiness and graceful shutdown.

pub mod artifacts;
pub mod auth;
pub mod capability_evidence;
pub mod cascade;
pub mod catalog;
pub mod config;
pub mod decision;
pub mod decisions;
pub mod evidence;
pub mod knowledge;
pub mod learning;
pub mod limits;
pub mod mcp;
pub mod metrics;
pub mod rest;
pub mod revocation;
pub mod security;
pub mod semantic;
pub mod server;
pub mod teacher;
#[cfg(feature = "teacher-http")]
pub mod teacher_http;

pub use alr_models::writer_lock::{
    DirWriterLock, DirectoryLockStatus, LockInspection, WriterLockError, WriterOwnerInfo,
};
pub use artifacts::{
    ActiveArtifactSnapshot, ArtifactError, ArtifactService, BatchCapabilityContext,
    CapabilityAuthorizationView, ConcurrencyHook, RaceBoundary,
};
pub use auth::{Auth, Principal, PrincipalSource};
pub use catalog::{KnowledgeCatalog, KnowledgeDescriptor, KnowledgeKind};
pub use config::{
    ArtifactProfile, CalibrationMode, CapabilityFallbackPolicy, CapabilityGovernanceMode,
    CapabilityPoliciesConfig, CapabilityPolicyConfig, Permission, PrincipalConfig, ServeConfig,
    ServeError,
};
pub use decision::DecisionRuntime;
pub use evidence::{
    EvaluationDatasetConfig, EvaluatorConfig, EvidenceMode, EvidencePolicy, SubmittedEvidence,
    VerifiedEvaluation,
};
pub use knowledge::KnowledgeService;
pub use learning::{LearningService, LearningServiceError, LearningSettings};
pub use limits::{InputLimitError, InputLimits};
pub use metrics::HttpMetrics;
pub use revocation::{AuthorityMode, RestoreStatus, RevocationGuard, RevocationKind};
pub use semantic::LINKED as SEMANTIC_LINKED;
pub use server::{run, spawn, spawn_with_shutdown, AppState};
pub use teacher::{TeacherConfig, TeacherService};

/// Version reported by the headless serving runtime.
pub const SERVE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Service identifier returned by `/health` and MCP `initialize`.
pub const SERVICE_NAME: &str = "alr-serve";
