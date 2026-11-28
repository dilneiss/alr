//! Local model store.
//!
//! The store is a directory of model folders, each holding a `manifest.json`
//! plus the pinned artifacts. The only way a model becomes loadable is a
//! successful verification against its manifest; a partial download, a stale
//! artifact from another revision or a truncated file is reported as a
//! failure, never silently accepted.

use crate::error::SemanticError;
use crate::manifest::{sha256_file, FileCheck, ModelManifest, Verification};
use std::path::{Path, PathBuf};

pub const ENV_MODEL_DIR: &str = "ALR_MODEL_DIR";
pub const MANIFEST_NAME: &str = "manifest.json";

#[derive(Debug, Clone)]
pub struct ModelStore {
    root: PathBuf,
}

impl ModelStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Resolve the store from the environment.
    ///
    /// Order: `ALR_MODEL_DIR`, then `./models/semantic`, then the workspace
    /// `models/semantic` relative to this crate (so tests and examples agree
    /// regardless of the working directory).
    pub fn from_env() -> Self {
        if let Ok(dir) = std::env::var(ENV_MODEL_DIR) {
            if !dir.trim().is_empty() {
                return Self::new(dir);
            }
        }
        let cwd = PathBuf::from("models/semantic");
        if cwd.is_dir() {
            return Self::new(cwd);
        }
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("models")
            .join("semantic");
        Self::new(workspace)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn model_dir(&self, slug: &str) -> PathBuf {
        self.root.join(slug)
    }

    /// Load and validate a manifest. Fails when the manifest itself is
    /// malformed or claims a mutable revision.
    pub fn manifest(&self, slug: &str) -> Result<ModelManifest, SemanticError> {
        let path = self.model_dir(slug).join(MANIFEST_NAME);
        if !path.is_file() {
            return Err(SemanticError::NotFound(format!(
                "{} (expected {})",
                slug,
                path.display()
            )));
        }
        ModelManifest::load(&path)
    }

    pub fn list(&self) -> Result<Vec<ModelManifest>, SemanticError> {
        let mut out = Vec::new();
        let entries = match std::fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(SemanticError::io(&self.root, e)),
        };
        for entry in entries {
            let entry = entry.map_err(|e| SemanticError::io(&self.root, e))?;
            if !entry.path().is_dir() {
                continue;
            }
            let manifest_path = entry.path().join(MANIFEST_NAME);
            if !manifest_path.is_file() {
                continue;
            }
            if let Ok(manifest) = ModelManifest::load(&manifest_path) {
                out.push(manifest);
            }
        }
        out.sort_by(|a, b| a.slug.cmp(&b.slug));
        Ok(out)
    }

    /// Verify every declared file: presence, byte size and SHA-256.
    pub fn verify(&self, slug: &str) -> Result<Verification, SemanticError> {
        let manifest = self.manifest(slug)?;
        let dir = self.model_dir(slug);
        let mut checks = Vec::with_capacity(manifest.files.len());
        for file in &manifest.files {
            let path = dir.join(&file.path);
            let mut check = FileCheck {
                path: file.path.clone(),
                expected_bytes: file.bytes,
                actual_bytes: None,
                expected_sha256: file.sha256.clone(),
                actual_sha256: None,
                ok: false,
                detail: String::new(),
            };
            match std::fs::metadata(&path) {
                Ok(meta) => {
                    check.actual_bytes = Some(meta.len());
                    if meta.len() != file.bytes {
                        check.detail = format!(
                            "size mismatch: manifest {} bytes, file {} bytes",
                            file.bytes,
                            meta.len()
                        );
                        checks.push(check);
                        continue;
                    }
                    match sha256_file(&path) {
                        Ok((digest, _)) => {
                            check.actual_sha256 = Some(digest.clone());
                            if digest == file.sha256 {
                                check.ok = true;
                                check.detail = "ok".into();
                            } else {
                                check.detail = "sha256 mismatch".into();
                            }
                        }
                        Err(e) => check.detail = format!("unreadable: {e}"),
                    }
                }
                Err(_) => check.detail = "missing".into(),
            }
            checks.push(check);
        }
        let ok = checks.iter().all(|c| c.ok);
        Ok(Verification {
            slug: slug.to_string(),
            model_dir: dir.display().to_string(),
            manifest_sha256: manifest.compute_sha256(),
            files: checks,
            ok,
        })
    }

    /// Guard used before any load: refuse to build a session from unverified
    /// bytes.
    pub fn require_verified(&self, slug: &str) -> Result<ModelManifest, SemanticError> {
        let verification = self.verify(slug)?;
        if !verification.ok {
            let detail = verification
                .failures()
                .iter()
                .map(|f| format!("{}: {}", f.path, f.detail))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(SemanticError::Integrity {
                path: verification.model_dir,
                detail,
            });
        }
        self.manifest(slug)
    }

    pub fn file_path(&self, slug: &str, file: &str) -> PathBuf {
        self.model_dir(slug).join(file)
    }

    /// Import artifacts from a directory laid out like the manifest (useful for
    /// air-gapped machines: copy the files, then `alr models import`).
    pub fn import(&self, source_dir: &Path, slug: &str) -> Result<Verification, SemanticError> {
        let source_manifest = source_dir.join(MANIFEST_NAME);
        let manifest = ModelManifest::load(&source_manifest)?;
        if manifest.slug != slug {
            return Err(SemanticError::Manifest {
                slug: slug.to_string(),
                detail: format!("source manifest declares slug `{}`", manifest.slug),
            });
        }
        let target = self.model_dir(slug);
        std::fs::create_dir_all(&target).map_err(|e| SemanticError::io(&target, e))?;
        for file in &manifest.files {
            let from = source_dir.join(&file.path);
            let to = target.join(&file.path);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|e| SemanticError::io(parent, e))?;
            }
            std::fs::copy(&from, &to).map_err(|e| SemanticError::io(&from, e))?;
        }
        std::fs::copy(&source_manifest, target.join(MANIFEST_NAME))
            .map_err(|e| SemanticError::io(&source_manifest, e))?;
        self.verify(slug)
    }

    /// Remove a model directory. Only removes inside the configured root.
    pub fn remove(&self, slug: &str) -> Result<(), SemanticError> {
        let dir = self.model_dir(slug);
        if !dir.starts_with(&self.root) {
            return Err(SemanticError::Manifest {
                slug: slug.to_string(),
                detail: "refusing to remove a path outside the model root".into(),
            });
        }
        if !dir.exists() {
            return Err(SemanticError::NotFound(dir.display().to_string()));
        }
        std::fs::remove_dir_all(&dir).map_err(|e| SemanticError::io(&dir, e))
    }
}

impl ModelStore {
    /// Explicit, pinned download of every declared file.
    ///
    /// This is the only network path in the crate and it is never called
    /// implicitly: a load uses whatever is already on disk and refuses to run
    /// if verification fails. Files are written to a temporary name and renamed
    /// only after their SHA-256 matches, so an interrupted download cannot leave
    /// a half-file that later looks valid.
    pub async fn download(&self, slug: &str) -> Result<Verification, SemanticError> {
        let manifest = self.manifest(slug)?;
        let dir = self.model_dir(slug);
        std::fs::create_dir_all(&dir).map_err(|e| SemanticError::io(&dir, e))?;
        let client = reqwest::Client::builder()
            .user_agent(concat!("alr-semantic/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| SemanticError::Http(e.to_string()))?;
        for file in &manifest.files {
            let remote = file
                .remote_path
                .clone()
                .unwrap_or_else(|| file.path.clone());
            let url = format!(
                "https://huggingface.co/{}/resolve/{}/{}",
                manifest.repo, manifest.revision, remote
            );
            let response = client
                .get(&url)
                .send()
                .await
                .map_err(|e| SemanticError::Http(format!("{url}: {e}")))?;
            if !response.status().is_success() {
                return Err(SemanticError::Http(format!(
                    "{url}: HTTP {}",
                    response.status()
                )));
            }
            let target = dir.join(&file.path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| SemanticError::io(parent, e))?;
            }
            let tmp = dir.join(format!("{}.part", file.path));
            let mut written = 0u64;
            {
                use std::io::Write;
                let mut out =
                    std::fs::File::create(&tmp).map_err(|e| SemanticError::io(&tmp, e))?;
                let mut stream = response;
                while let Some(chunk) = stream
                    .chunk()
                    .await
                    .map_err(|e| SemanticError::Http(format!("{url}: {e}")))?
                {
                    out.write_all(&chunk)
                        .map_err(|e| SemanticError::io(&tmp, e))?;
                    written += chunk.len() as u64;
                }
                out.flush().map_err(|e| SemanticError::io(&tmp, e))?;
            }
            if written != file.bytes {
                let _ = std::fs::remove_file(&tmp);
                return Err(SemanticError::Integrity {
                    path: target.display().to_string(),
                    detail: format!("expected {} bytes, downloaded {written}", file.bytes),
                });
            }
            let (digest, _) = sha256_file(&tmp)?;
            if digest != file.sha256 {
                let _ = std::fs::remove_file(&tmp);
                return Err(SemanticError::Integrity {
                    path: target.display().to_string(),
                    detail: format!("sha256 {digest} != manifest {}", file.sha256),
                });
            }
            std::fs::rename(&tmp, &target).map_err(|e| SemanticError::io(&target, e))?;
        }
        self.verify(slug)
    }
}

/// Bytes currently occupied by a model directory. Reported so capacity
/// budgets can be stated in bytes, not only in example counts.
pub fn directory_bytes(dir: &Path) -> u64 {
    let mut total = 0;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            total += directory_bytes(&path);
        } else if let Ok(meta) = entry.metadata() {
            total += meta.len();
        }
    }
    total
}
