//! Pinned, verifiable model manifests.
//!
//! A manifest is the only thing that authorizes loading a model. It names an
//! exact upstream revision, the SHA-256 and byte size of every file, the
//! declared license, the pooling/prefix contract and — for NLI — the label
//! ordering taken from the model configuration. Loading never guesses any of
//! these.

use crate::error::SemanticError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const MANIFEST_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    /// Sentence embedding encoder (E5 family).
    Embedding,
    /// Natural language inference classifier.
    Entailment,
}

impl Family {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Embedding => "embedding",
            Self::Entailment => "entailment",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelFile {
    /// Path inside the model directory.
    pub path: String,
    /// Path inside the upstream repository when it differs from `path` (the E5
    /// and MiniLM ONNX exports live under `onnx/`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_path: Option<String>,
    pub sha256: String,
    pub bytes: u64,
}

/// Contract the encoder must satisfy. Any deviation is an error, not a
/// "close enough" fallback: mean pooling over the wrong mask silently changes
/// every downstream number.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncoderSpec {
    pub dimension: usize,
    pub pooling: Pooling,
    pub normalize: bool,
    pub query_prefix: String,
    pub passage_prefix: String,
    pub max_tokens: usize,
    /// Upstream file that documents the contract.
    pub documented_by: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pooling {
    /// Mean over tokens where `attention_mask == 1`.
    AttentionMaskedMean,
    /// The `[CLS]` position.
    Cls,
}

impl Pooling {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AttentionMaskedMean => "attention_masked_mean",
            Self::Cls => "cls",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelManifest {
    pub schema: u32,
    pub slug: String,
    pub family: Family,
    /// Upstream Hugging Face repository.
    pub repo: String,
    /// Immutable commit sha, never a branch name.
    pub revision: String,
    pub license: String,
    pub architecture: String,
    pub files: Vec<ModelFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoder: Option<EncoderSpec>,
    /// Label order exactly as declared by the model configuration. For NLI this
    /// is the load-bearing field: index 0 is not assumed to be entailment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<String>>,
    pub notes: String,
    /// SHA-256 over the canonical form of this manifest (see [`Self::compute_sha256`]).
    #[serde(default)]
    pub manifest_sha256: String,
}

impl ModelManifest {
    pub fn load(path: &Path) -> Result<Self, SemanticError> {
        let text = std::fs::read_to_string(path).map_err(|e| SemanticError::io(path, e))?;
        let manifest: ModelManifest =
            serde_json::from_str(&text).map_err(|e| SemanticError::Manifest {
                slug: path.display().to_string(),
                detail: e.to_string(),
            })?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), SemanticError> {
        let err = |detail: String| SemanticError::Manifest {
            slug: self.slug.clone(),
            detail,
        };
        if self.schema != MANIFEST_SCHEMA {
            return Err(err(format!(
                "schema {} != supported {}",
                self.schema, MANIFEST_SCHEMA
            )));
        }
        if self.slug.trim().is_empty() {
            return Err(err("empty slug".into()));
        }
        if self.files.is_empty() {
            return Err(err("manifest lists no files".into()));
        }
        for file in &self.files {
            if file.sha256.len() != 64 || !file.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(err(format!("{} has no valid sha256", file.path)));
            }
            if file.bytes == 0 {
                return Err(err(format!("{} declares zero bytes", file.path)));
            }
            if file.path.contains("..") || file.path.starts_with('/') {
                return Err(err(format!("{} escapes the model directory", file.path)));
            }
        }
        // A revision must be an immutable 40-char commit sha.
        if self.revision.len() != 40 || !self.revision.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(err("revision must be a 40-character commit sha".into()));
        }
        if self.license.trim().is_empty() {
            return Err(err("license must be declared".into()));
        }
        match self.family {
            Family::Embedding => {
                let spec = self
                    .encoder
                    .as_ref()
                    .ok_or_else(|| err("embedding model without encoder spec".into()))?;
                if spec.dimension == 0 {
                    return Err(err("encoder dimension must be positive".into()));
                }
                if spec.max_tokens == 0 || spec.max_tokens > 512 {
                    return Err(err("max_tokens must be in 1..=512".into()));
                }
            }
            Family::Entailment => {
                let labels = self
                    .labels
                    .as_ref()
                    .ok_or_else(|| err("entailment model without label mapping".into()))?;
                if labels.len() != 3 {
                    return Err(err(format!(
                        "entailment model must map three labels, found {}",
                        labels.len()
                    )));
                }
                let mut seen = Vec::new();
                for label in labels {
                    let normalized = label.to_ascii_lowercase();
                    let kind = if normalized.contains("entail") {
                        "entailment"
                    } else if normalized.contains("contradict") {
                        "contradiction"
                    } else if normalized.contains("neutral") {
                        "neutral"
                    } else {
                        return Err(err(format!("unknown NLI label `{label}`")));
                    };
                    if seen.contains(&kind) {
                        return Err(err(format!("duplicate NLI label kind `{kind}`")));
                    }
                    seen.push(kind);
                }
            }
        }
        Ok(())
    }

    /// Canonical hash over the descriptor fields. It is stable across
    /// whitespace changes, so two checkouts of the same manifest agree.
    pub fn compute_sha256(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(b"alr-model-manifest-v1\n");
        hasher.update(self.slug.as_bytes());
        hasher.update(b"\n");
        hasher.update(self.repo.as_bytes());
        hasher.update(b"\n");
        hasher.update(self.revision.as_bytes());
        hasher.update(b"\n");
        hasher.update(self.license.as_bytes());
        hasher.update(b"\n");
        hasher.update(self.architecture.as_bytes());
        hasher.update(b"\n");
        for file in &self.files {
            hasher.update(file.path.as_bytes());
            hasher.update(b":");
            hasher.update(file.sha256.as_bytes());
            hasher.update(b":");
            hasher.update(file.bytes.to_le_bytes());
            hasher.update(b"\n");
        }
        if let Some(spec) = &self.encoder {
            hasher.update(format!(
                "enc:{}:{}:{}:{}:{}:{}\n",
                spec.dimension,
                spec.pooling.as_str(),
                spec.normalize,
                spec.query_prefix,
                spec.passage_prefix,
                spec.max_tokens
            ));
        }
        if let Some(labels) = &self.labels {
            hasher.update(b"labels:");
            hasher.update(labels.join("|").as_bytes());
            hasher.update(b"\n");
        }
        hex::encode(hasher.finalize())
    }

    pub fn model_file(&self, name: &str) -> Option<&ModelFile> {
        self.files.iter().find(|f| f.path == name)
    }

    pub fn nli_label_index(&self, kind: crate::entailment::EntailmentLabel) -> Option<usize> {
        let labels = self.labels.as_ref()?;
        let needle = match kind {
            crate::entailment::EntailmentLabel::Entailment => "entail",
            crate::entailment::EntailmentLabel::Contradiction => "contradict",
            crate::entailment::EntailmentLabel::Neutral => "neutral",
        };
        labels
            .iter()
            .position(|l| l.to_ascii_lowercase().contains(needle))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileCheck {
    pub path: String,
    pub expected_bytes: u64,
    pub actual_bytes: Option<u64>,
    pub expected_sha256: String,
    pub actual_sha256: Option<String>,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Verification {
    pub slug: String,
    pub model_dir: String,
    pub manifest_sha256: String,
    pub files: Vec<FileCheck>,
    pub ok: bool,
}

impl Verification {
    pub fn failures(&self) -> Vec<&FileCheck> {
        self.files.iter().filter(|f| !f.ok).collect()
    }

    /// Short human summary, used by the CLI and by report generation.
    pub fn summary(&self) -> String {
        if self.ok {
            format!("{}: {} file(s) verified", self.slug, self.files.len())
        } else {
            format!(
                "{}: {} of {} file(s) failed verification",
                self.slug,
                self.failures().len(),
                self.files.len()
            )
        }
    }
}

/// Streaming SHA-256 of a file, so a 500 MB artifact never has to be held in
/// memory to be verified.
pub fn sha256_file(path: &Path) -> Result<(String, u64), SemanticError> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| SemanticError::io(path, e))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let read = file
            .read(&mut buf)
            .map_err(|e| SemanticError::io(path, e))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
        total += read as u64;
    }
    Ok((hex::encode(hasher.finalize()), total))
}
