//! V2 evaluation partitions for the Kit-JEV catalog.
//!
//! The v1 split (`kit_split`) reached its limit: its holdout was consulted during
//! the previous round (one accepted state plus one revert), so it can no longer be
//! called untouched. It is preserved as `historical_holdout`.
//!
//! This module defines the evaluation schema the V3 round uses:
//!
//! ```text
//! dev                 tuning only (same apps as v1 dev)
//! calibration         fitting calibrators only
//! validation          checking calibrated models, never used to fit
//! sealed_final        not evaluated by the development agent at all
//! historical_holdout  v1 holdout, already consulted, kept for continuity
//! ```
//!
//! The three new parts are carved out of the **v1 holdout**, because those apps
//! never influenced a heuristic. Splitting them by a salted hash of the app id
//! keeps templates and near-duplicates from straddling a boundary, since the unit
//! is still the app.
//!
//! Honest limitation: the same agent that wrote this split also knows which apps
//! are sealed. The protection against reading them is procedural (an explicit
//! opt-in flag plus an access log), not cryptographic. The maintainer should run
//! the sealed evaluation on a machine where the development tree is not present.

use crate::kit_jev::KitCatalog;
use crate::kit_split::{sha256_hex, SplitPart};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const PARTITION_VERSION: u32 = 2;
pub const SALT: &str = "kit-jev-v2-partitions";
pub const MANIFEST_V2_PATH: &str = "data/splits/kit-jev-v2.json";
/// Environment variable that must be set to evaluate the sealed partition.
pub const SEALED_ENV: &str = "ALR_ALLOW_SEALED";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Partition {
    Dev,
    Calibration,
    Validation,
    SealedFinal,
    HistoricalHoldout,
    All,
}

impl Partition {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.to_ascii_lowercase().replace('_', "-").as_str() {
            "dev" | "development" => Some(Partition::Dev),
            "calibration" | "cal" => Some(Partition::Calibration),
            "validation" | "val" => Some(Partition::Validation),
            "sealed" | "sealed-final" | "final" => Some(Partition::SealedFinal),
            "historical" | "historical-holdout" | "holdout" => Some(Partition::HistoricalHoldout),
            "all" => Some(Partition::All),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Partition::Dev => "dev",
            Partition::Calibration => "calibration",
            Partition::Validation => "validation",
            Partition::SealedFinal => "sealed_final",
            Partition::HistoricalHoldout => "historical_holdout",
            Partition::All => "all",
        }
    }

    /// Whether the partition may be read without an explicit opt-in.
    pub fn is_readable(&self) -> bool {
        match self {
            Partition::SealedFinal => std::env::var(SEALED_ENV).map(|v| v == "1").unwrap_or(false),
            _ => true,
        }
    }

    pub fn includes(&self, app_id: &str) -> bool {
        match self {
            Partition::All => true,
            Partition::HistoricalHoldout => {
                crate::kit_split::app_split(app_id) == crate::kit_split::Split::Holdout
            }
            other => partition_of(app_id) == *other,
        }
    }
}

/// Deterministic partition of an app.
///
/// Apps used for tuning (v1 dev) stay in `dev`. The v1 holdout is re-partitioned
/// into calibration/validation/sealed with a different salt so the three are
/// disjoint and stable.
pub fn partition_of(app_id: &str) -> Partition {
    if crate::kit_split::app_split(app_id) == crate::kit_split::Split::Dev {
        return Partition::Dev;
    }
    let mut hasher = Sha256::new();
    hasher.update(SALT.as_bytes());
    hasher.update(b":");
    hasher.update(app_id.as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    let bucket = u64::from_be_bytes(bytes) % 100;
    if bucket < 40 {
        Partition::Calibration
    } else if bucket < 70 {
        Partition::Validation
    } else {
        Partition::SealedFinal
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartitionManifest {
    pub version: u32,
    pub created: String,
    pub source: String,
    pub source_sha256: String,
    pub rule: String,
    pub salt: String,
    pub parts: BTreeMap<String, SplitPart>,
    /// SHA-256 over the canonical content of the manifest (without this field).
    pub integrity: String,
}

impl PartitionManifest {
    pub fn build(catalog: &KitCatalog, source: &str, source_bytes: &[u8], created: &str) -> Self {
        let mut parts: BTreeMap<String, SplitPart> = BTreeMap::new();
        for name in [
            "dev",
            "calibration",
            "validation",
            "sealed_final",
            "historical_holdout",
        ] {
            parts.insert(
                name.to_string(),
                SplitPart {
                    apps: Vec::new(),
                    checks: 0,
                    questions: 0,
                },
            );
        }
        for app in catalog.apps.iter().filter(|a| a.modelo) {
            let checks: usize = app.casos.iter().map(|c| c.esperado.len()).sum();
            let questions: usize = app.casos.iter().map(|c| c.request.questions.len()).sum();
            let mut targets: Vec<&str> = vec![partition_of(&app.id).as_str()];
            if crate::kit_split::app_split(&app.id) == crate::kit_split::Split::Holdout {
                targets.push("historical_holdout");
            }
            for target in targets {
                if let Some(part) = parts.get_mut(target) {
                    part.apps.push(app.id.clone());
                    part.checks += checks;
                    part.questions += questions;
                }
            }
        }
        for part in parts.values_mut() {
            part.apps.sort();
            part.apps.dedup();
        }
        let mut manifest = Self {
            version: PARTITION_VERSION,
            created: created.to_string(),
            source: source.to_string(),
            source_sha256: sha256_hex(source_bytes),
            rule: "v1 dev stays dev; v1 holdout re-partitioned 40/30/30 by salted SHA-256"
                .to_string(),
            salt: SALT.to_string(),
            parts,
            integrity: String::new(),
        };
        manifest.integrity = manifest.compute_integrity();
        manifest
    }

    pub fn compute_integrity(&self) -> String {
        let canonical = serde_json::json!({
            "version": self.version,
            "source": self.source,
            "source_sha256": self.source_sha256,
            "rule": self.rule,
            "salt": self.salt,
            "parts": self.parts,
        });
        sha256_hex(canonical.to_string().as_bytes())
    }

    /// Recomputes the partition and compares it with the stored one.
    pub fn verify(&self, catalog: &KitCatalog, source_bytes: &[u8]) -> Result<(), String> {
        if sha256_hex(source_bytes) != self.source_sha256 {
            return Err("catalog bytes differ from the manifest".to_string());
        }
        let rebuilt = Self::build(catalog, &self.source, source_bytes, &self.created);
        if rebuilt.parts != self.parts {
            return Err("partition membership differs from the manifest".to_string());
        }
        if self.compute_integrity() != self.integrity {
            return Err("manifest integrity hash mismatch".to_string());
        }
        Ok(())
    }

    pub fn part(&self, partition: Partition) -> Option<&SplitPart> {
        self.parts.get(partition.as_str())
    }

    pub fn is_disjoint(&self, a: Partition, b: Partition) -> bool {
        match (self.part(a), self.part(b)) {
            (Some(x), Some(y)) => !x.apps.iter().any(|id| y.apps.contains(id)),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partitions_are_disjoint_and_cover_the_catalog() {
        for id in ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"] {
            let p = partition_of(id);
            let memberships = [
                Partition::Dev,
                Partition::Calibration,
                Partition::Validation,
            ]
            .iter()
            .filter(|candidate| candidate.includes(id))
            .count();
            // dev is exclusive; calibration/validation/sealed are exclusive among
            // themselves.
            assert!(memberships <= 1, "{id} appears in more than one partition");
            if p == Partition::Dev {
                assert!(Partition::Dev.includes(id));
            } else {
                assert!(
                    p == Partition::Calibration
                        || p == Partition::Validation
                        || p == Partition::SealedFinal
                );
            }
        }
    }

    #[test]
    fn assignment_is_stable_across_calls() {
        let first = partition_of("app-123");
        for _ in 0..10 {
            assert_eq!(first, partition_of("app-123"));
        }
    }

    #[test]
    fn sealed_is_not_readable_without_opt_in() {
        // The test environment must not have the opt-in set.
        std::env::remove_var(SEALED_ENV);
        assert!(!Partition::SealedFinal.is_readable());
        assert!(Partition::Validation.is_readable());
    }
}
