//! Structured errors for the semantic backend.
//!
//! Every failure that could silently degrade a semantic measurement is a
//! distinct variant: a missing artifact must never look like a model that
//! answered badly.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum SemanticError {
    #[error("model artifact not found: {0}")]
    NotFound(String),

    #[error("artifact integrity check failed for {path}: {detail}")]
    Integrity { path: String, detail: String },

    #[error("invalid model manifest {slug}: {detail}")]
    Manifest { slug: String, detail: String },

    #[error("model {0} is not available on this platform")]
    UnsupportedPlatform(String),

    #[error("tokenization failed: {0}")]
    Tokenization(String),

    #[error("onnx session failed to load {path}: {detail}")]
    Session { path: String, detail: String },

    #[error("inference failed: {0}")]
    Inference(String),

    #[error("model {0} has no verified artifact; run `alr models verify`")]
    Unavailable(String),

    #[error("inference time budget exceeded: {0}")]
    Budget(String),

    #[error("unsupported model output {name}: {detail}")]
    UnsupportedOutput { name: String, detail: String },

    #[error("io error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("http error: {0}")]
    Http(String),
}

impl SemanticError {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    /// Stable machine-readable code, used in diagnostics and audit records.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound(_) => "not_found",
            Self::Integrity { .. } => "integrity_failed",
            Self::Manifest { .. } => "invalid_manifest",
            Self::UnsupportedPlatform(_) => "unsupported_platform",
            Self::Tokenization(_) => "tokenization_failed",
            Self::Session { .. } => "session_load_failed",
            Self::Inference(_) => "inference_failed",
            Self::Unavailable(_) => "unavailable",
            Self::Budget(_) => "budget_exceeded",
            Self::UnsupportedOutput { .. } => "unsupported_output",
            Self::Io { .. } => "io_error",
            Self::Http(_) => "http_error",
        }
    }
}
