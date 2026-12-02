//! Frozen development / holdout split for the Kit-JEV catalog.
//!
//! The Kit is a public compatibility reference. If its answers influence the
//! development of heuristics, it stops being independent evidence. This module
//! therefore freezes a split *before* any semantic change:
//!
//! * the unit is the **app**, never an individual question, so templates and
//!   near-duplicate cases from the same app cannot straddle the boundary;
//! * the assignment is a pure function of the app id hash, so it is reproducible
//!   without shipping a list;
//! * the manifest records the source hash, the rule and an integrity hash over
//!   the selected ids, so tampering or a regenerated catalog is detectable.
//!
//! Tuning happens on `dev`. The `holdout` is measured once per accepted change
//! and reported as-is.

use crate::kit_jev::KitCatalog;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const SPLIT_VERSION: u32 = 1;
/// Fraction of apps assigned to development (0-99 scale).
pub const DEV_PERCENT: u64 = 60;

/// Which side of the split a record belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Split {
    Dev,
    Holdout,
    All,
}

impl Split {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "dev" | "development" | "train" => Some(Split::Dev),
            "holdout" | "test" => Some(Split::Holdout),
            "all" => Some(Split::All),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Split::Dev => "dev",
            Split::Holdout => "holdout",
            Split::All => "all",
        }
    }

    pub fn includes(&self, app_id: &str) -> bool {
        match self {
            Split::All => true,
            Split::Dev => app_split(app_id) == Split::Dev,
            Split::Holdout => app_split(app_id) == Split::Holdout,
        }
    }
}

/// Deterministic assignment of an app to a side of the split.
pub fn app_split(app_id: &str) -> Split {
    let digest = Sha256::digest(app_id.as_bytes());
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    let bucket = u64::from_be_bytes(bytes) % 100;
    if bucket < DEV_PERCENT {
        Split::Dev
    } else {
        Split::Holdout
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitPart {
    pub apps: Vec<String>,
    pub checks: usize,
    pub questions: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitManifest {
    pub version: u32,
    pub created: String,
    pub source: String,
    pub source_sha256: String,
    pub rule: String,
    pub dev: SplitPart,
    pub holdout: SplitPart,
    /// SHA-256 over the canonical content of the manifest (without this field).
    pub integrity: String,
}

impl SplitManifest {
    /// Builds the manifest from the catalog and the raw catalog bytes.
    pub fn build(catalog: &KitCatalog, source: &str, source_bytes: &[u8], created: &str) -> Self {
        let mut dev = SplitPart {
            apps: Vec::new(),
            checks: 0,
            questions: 0,
        };
        let mut holdout = SplitPart {
            apps: Vec::new(),
            checks: 0,
            questions: 0,
        };
        for app in catalog.apps.iter().filter(|a| a.modelo) {
            let checks: usize = app.casos.iter().map(|c| c.esperado.len()).sum();
            let questions: usize = app.casos.iter().map(|c| c.request.questions.len()).sum();
            let part = if app_split(&app.id) == Split::Dev {
                &mut dev
            } else {
                &mut holdout
            };
            part.apps.push(app.id.clone());
            part.checks += checks;
            part.questions += questions;
        }
        dev.apps.sort();
        holdout.apps.sort();

        let mut manifest = Self {
            version: SPLIT_VERSION,
            created: created.to_string(),
            source: source.to_string(),
            source_sha256: sha256_hex(source_bytes),
            rule: format!(
                "sha256(app.id)[0..8] big-endian mod 100 < {DEV_PERCENT} => dev, else holdout"
            ),
            dev,
            holdout,
            integrity: String::new(),
        };
        manifest.integrity = manifest.compute_integrity();
        manifest
    }

    fn compute_integrity(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.version.to_le_bytes());
        hasher.update(self.source.as_bytes());
        hasher.update(self.source_sha256.as_bytes());
        hasher.update(self.rule.as_bytes());
        for app in &self.dev.apps {
            hasher.update(b"d:");
            hasher.update(app.as_bytes());
        }
        for app in &self.holdout.apps {
            hasher.update(b"h:");
            hasher.update(app.as_bytes());
        }
        format!("{:x}", hasher.finalize())
    }

    /// Recomputes the split from the catalog and compares it with the frozen
    /// manifest. Any drift (edited catalog, changed rule, edited app list) fails.
    pub fn verify(&self, catalog: &KitCatalog, source_bytes: &[u8]) -> Result<(), String> {
        if self.version != SPLIT_VERSION {
            return Err(format!(
                "manifest version {} != expected {SPLIT_VERSION}",
                self.version
            ));
        }
        verify_catalog_source_bytes(&self.source_sha256, catalog, source_bytes)?;
        if self.integrity != self.compute_integrity() {
            return Err("manifest integrity hash does not match its content".to_string());
        }
        let rebuilt = SplitManifest::build(catalog, &self.source, source_bytes, &self.created);
        if rebuilt.dev.apps != self.dev.apps || rebuilt.holdout.apps != self.holdout.apps {
            return Err("recomputed split differs from the frozen app lists".to_string());
        }
        for (name, part) in [("dev", &self.dev), ("holdout", &self.holdout)] {
            let overlap: Vec<&String> = part
                .apps
                .iter()
                .filter(|id| {
                    let other = if name == "dev" {
                        &self.holdout.apps
                    } else {
                        &self.dev.apps
                    };
                    other.contains(id)
                })
                .collect();
            if !overlap.is_empty() {
                return Err(format!("{name} split overlaps the other side: {overlap:?}"));
            }
        }
        Ok(())
    }
}

/// SHA-256 of the historical Portuguese Kit-JEV catalog pinned by V1/V2 split manifests.
pub const LEGACY_PTBR_CATALOG_SHA256: &str =
    "efce977ca9e87d68758a62f3de4dde5f93424c1d6ef46bc6cb308962cfb6043d";
/// SHA-256 of the maintainer EN-localized catalog (title/summary localized; identical IDs, models, cases, and keys).
pub const LOCALIZED_EN_CATALOG_SHA256: &str =
    "5798549b385161c1f93daf728c596e3942d775bf8080445fd9e9c476808a2f52";

/// Verifies raw catalog bytes against a frozen split source digest while accepting only
/// the exact immutable localized EN catalog revision with unchanged structural counts.
pub fn verify_catalog_source_bytes(
    expected_source_sha256: &str,
    catalog: &KitCatalog,
    source_bytes: &[u8],
) -> Result<(), String> {
    let got_sha = sha256_hex(source_bytes);
    if got_sha == expected_source_sha256 {
        return Ok(());
    }
    if expected_source_sha256 == LEGACY_PTBR_CATALOG_SHA256
        && got_sha == LOCALIZED_EN_CATALOG_SHA256
    {
        let structure_ok = catalog.total == 100
            && catalog.modelos == 83
            && catalog.com_exemplos == 49
            && catalog.com_gabarito == 42;
        if structure_ok {
            return Ok(());
        }
        return Err("localized catalog structural counts differ from frozen split".to_string());
    }
    Err(format!(
        "source catalog changed: expected sha256 {expected_source_sha256}, got {got_sha}"
    ))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Path of the frozen manifest, relative to the repository root.
pub const MANIFEST_PATH: &str = "data/splits/kit-jev-v1.json";

/// Loads the frozen manifest from the repository root or from the crate dir.
pub fn load_manifest() -> Result<SplitManifest, String> {
    let mut tried: Vec<String> = Vec::new();
    for path in [
        MANIFEST_PATH.to_string(),
        format!("../../{MANIFEST_PATH}"),
        format!("../{MANIFEST_PATH}"),
    ] {
        tried.push(path.clone());
        match std::fs::read_to_string(&path) {
            Ok(raw) => {
                return serde_json::from_str(&raw)
                    .map_err(|e| format!("{path} is not a valid manifest: {e}"))
            }
            Err(_) => continue,
        }
    }
    Err(format!(
        "split manifest not found (tried {tried:?}); create it with `cargo run -p alr-cli --example kit_eval -- --freeze`"
    ))
}

/// Reads the catalog bytes and the parsed catalog from the same source path.
pub fn load_catalog_bytes() -> Result<(Vec<u8>, KitCatalog), String> {
    for path in ["data/kit_jev_100.json", "../../data/kit_jev_100.json"] {
        if let Ok(bytes) = std::fs::read(path) {
            let catalog = serde_json::from_slice(&bytes)
                .map_err(|e| format!("{path} is not a valid catalog: {e}"))?;
            return Ok((bytes, catalog));
        }
    }
    Err("data/kit_jev_100.json not found".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_assignment_is_deterministic_and_disjoint() {
        let mut dev = 0;
        let mut holdout = 0;
        for i in 0..500 {
            let id = format!("app-{i}");
            let first = app_split(&id);
            assert_eq!(first, app_split(&id));
            match first {
                Split::Dev => dev += 1,
                Split::Holdout => holdout += 1,
                Split::All => unreachable!(),
            }
        }
        assert_eq!(dev + holdout, 500);
        // A stable hash should be roughly balanced; assert a wide sanity band.
        assert!(dev > 200 && dev < 400, "dev={dev} holdout={holdout}");
    }

    #[test]
    fn integrity_changes_when_an_app_id_changes() {
        let catalog = KitCatalog {
            versao: 1,
            gerado_em: "2026-11-27".to_string(),
            origem: "test".to_string(),
            total: 0,
            modelos: 0,
            com_exemplos: 0,
            com_gabarito: 0,
            apps: Vec::new(),
        };
        let bytes = b"catalog";
        let a = SplitManifest::build(&catalog, "x", bytes, "now");
        let mut b = a.clone();
        b.dev.apps.push("injected".to_string());
        assert_ne!(a.compute_integrity(), b.compute_integrity());
        assert!(b.verify(&catalog, bytes).is_err());
    }

    #[test]
    fn verify_catalog_source_accepts_immutable_localized_en_only_with_tamper_rejection() {
        let mut catalog = KitCatalog {
            versao: 1,
            gerado_em: "2026-12-01T15:25:30.041Z".to_string(),
            origem: "examples/kit-jev".to_string(),
            total: 100,
            modelos: 83,
            com_exemplos: 49,
            com_gabarito: 42,
            apps: Vec::new(),
        };
        if let Ok((bytes, real_catalog)) = load_catalog_bytes() {
            assert!(
                verify_catalog_source_bytes(LEGACY_PTBR_CATALOG_SHA256, &real_catalog, &bytes)
                    .is_ok()
            );
            let mut tampered = bytes.clone();
            tampered.extend_from_slice(b"\n");
            assert!(verify_catalog_source_bytes(
                LEGACY_PTBR_CATALOG_SHA256,
                &real_catalog,
                &tampered
            )
            .is_err());
        }
        catalog.modelos = 82;
        assert!(verify_catalog_source_bytes(LEGACY_PTBR_CATALOG_SHA256, &catalog, b"{}").is_err());
    }
}
