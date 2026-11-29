//! External benchmark dataset management with structural evaluation isolation.
//!
//! Development runners receive ONLY [`DevDatasetBundle`] / [`Assin2DevBundle`]
//! (containing `train`, `calibration`, and `validation` partitions exported to
//! `data/datasets/dev_export/<id>/`). Final evaluation inputs and labels live
//! exclusively under [`sealed_final_eval`] in a separate root directory outside
//! the normal development workspace (`ALR_FINAL_EVAL_DIR` or OS local-data dir).
//!
//! By construction:
//! * [`DevDatasetBundle`] has no field, path, or method to read final test rows.
//! * `FinalEvalStore` separates unlabeled inputs from truth labels and refuses
//!   to load from inside the development export tree.
//! * All partition assignments are deterministic via SHA-256 and verified
//!   disjoint across `train`, `calibration`, `validation`, and `final_test`.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const DATASET_MANIFEST_SCHEMA: u32 = 1;
pub const ENV_DATASET_DIR: &str = "ALR_DATASET_DIR";
pub const ENV_FINAL_EVAL_DIR: &str = "ALR_FINAL_EVAL_DIR";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatasetFileSpec {
    pub path: String,
    pub url: String,
    pub sha256: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatasetManifest {
    pub schema: u32,
    pub dataset_id: String,
    pub original_author: String,
    pub source_url: String,
    pub revision: String,
    pub license: String,
    pub attribution: String,
    pub language: String,
    pub task: String,
    pub files: Vec<DatasetFileSpec>,
    pub partitions: Vec<String>,
    pub sample_counts: BTreeMap<String, serde_json::Value>,
    pub label_mapping: BTreeMap<String, serde_json::Value>,
    pub provenance: String,
    pub known_contamination_risks: Vec<String>,
}

impl DatasetManifest {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read dataset manifest {}", path.display()))?;
        let manifest: Self = serde_json::from_str(&raw)
            .with_context(|| format!("invalid dataset manifest JSON {}", path.display()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<()> {
        if self.schema != DATASET_MANIFEST_SCHEMA {
            bail!(
                "unsupported dataset manifest schema {} (expected {})",
                self.schema,
                DATASET_MANIFEST_SCHEMA
            );
        }
        if self.dataset_id.trim().is_empty() {
            bail!("dataset_id must not be empty");
        }
        if self.revision.trim().is_empty() {
            bail!("revision must not be empty");
        }
        if self.files.is_empty() {
            bail!("dataset manifest {} lists no files", self.dataset_id);
        }
        for file in &self.files {
            if file.sha256.len() != 64 || !file.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
                bail!("invalid sha256 for file {}", file.path);
            }
            if file.bytes == 0 {
                bail!("file {} declares zero bytes", file.path);
            }
            if file.path.contains("..") || file.path.starts_with('/') || file.path.starts_with('\\')
            {
                bail!("unsafe file path {}", file.path);
            }
        }
        Ok(())
    }

    pub fn canonical_sha256(&self) -> String {
        let serialized = serde_json::to_string(self).unwrap_or_default();
        sha256_hex(serialized.as_bytes())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IntentExample {
    pub id: String,
    pub text: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(default)]
    pub is_oos: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Assin2Entailment {
    Entailment,
    None,
}

impl Assin2Entailment {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Entailment => "Entailment",
            Self::None => "None",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "entailment" => Ok(Self::Entailment),
            "none" => Ok(Self::None),
            other => {
                bail!("unsupported ASSIN2 entailment label `{other}` (expected Entailment or None)")
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Assin2Pair {
    pub id: String,
    pub premise: String,
    pub hypothesis: String,
    pub entailment: Assin2Entailment,
    pub similarity: f64,
}

/// Development-only intent dataset bundle.
///
/// Contains ONLY `train`, `calibration`, and `validation`. It has no field or
/// accessor for final evaluation partitions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevDatasetBundle {
    pub manifest: DatasetManifest,
    pub train: Vec<IntentExample>,
    pub calibration: Vec<IntentExample>,
    pub validation: Vec<IntentExample>,
    pub split_sha256: String,
}

impl DevDatasetBundle {
    /// Deterministic nested balanced subset per class following `baselines-protocol.json`:
    /// sort each in-scope training class by `SHA256(UTF8(str(seed) + "\0" + text))`,
    /// cap `per_class` at the smallest class count in `train`, and take the prefix.
    pub fn sample_balanced_train(
        &self,
        seed: u64,
        per_class: usize,
    ) -> (Vec<IntentExample>, usize) {
        if per_class == 0 {
            return (Vec::new(), 0);
        }
        let mut by_label: BTreeMap<String, Vec<IntentExample>> = BTreeMap::new();
        for ex in &self.train {
            if ex.is_oos || ex.label == "oos" {
                continue;
            }
            by_label
                .entry(ex.label.clone())
                .or_default()
                .push(ex.clone());
        }
        if by_label.is_empty() {
            return (Vec::new(), 0);
        }
        let min_support = by_label.values().map(|v| v.len()).min().unwrap_or(0);
        let effective = per_class.min(min_support);
        let mut sampled = Vec::with_capacity(by_label.len() * effective);
        for (_label, mut items) in by_label {
            items.sort_by(|a, b| {
                let ha = sha256_seeded(seed, &a.text);
                let hb = sha256_seeded(seed, &b.text);
                ha.cmp(&hb).then_with(|| a.id.cmp(&b.id))
            });
            sampled.extend(items.into_iter().take(effective));
        }
        (sampled, effective)
    }

    pub fn taxonomy(&self) -> Vec<String> {
        let mut labels: BTreeSet<String> = BTreeSet::new();
        for ex in &self.train {
            if !ex.is_oos && ex.label != "oos" {
                labels.insert(ex.label.clone());
            }
        }
        labels.into_iter().collect()
    }

    pub fn min_train_support(&self) -> usize {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for ex in &self.train {
            if !ex.is_oos && ex.label != "oos" {
                *counts.entry(ex.label.as_str()).or_default() += 1;
            }
        }
        counts.values().copied().min().unwrap_or(0)
    }

    pub fn verify_disjoint(&self) -> Result<()> {
        let train_ids: BTreeSet<&str> = self.train.iter().map(|e| e.id.as_str()).collect();
        let cal_ids: BTreeSet<&str> = self.calibration.iter().map(|e| e.id.as_str()).collect();
        let val_ids: BTreeSet<&str> = self.validation.iter().map(|e| e.id.as_str()).collect();
        if !train_ids.is_disjoint(&cal_ids) {
            bail!("train and calibration overlap by id");
        }
        if !train_ids.is_disjoint(&val_ids) {
            bail!("train and validation overlap by id");
        }
        if !cal_ids.is_disjoint(&val_ids) {
            bail!("calibration and validation overlap by id");
        }
        Ok(())
    }
}

/// Development-only ASSIN 2 bundle (train, calibration, validation only).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Assin2DevBundle {
    pub manifest: DatasetManifest,
    pub train: Vec<Assin2Pair>,
    pub calibration: Vec<Assin2Pair>,
    pub validation: Vec<Assin2Pair>,
    pub split_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatasetFileStatus {
    pub path: String,
    pub expected_bytes: u64,
    pub actual_bytes: Option<u64>,
    pub expected_sha256: String,
    pub actual_sha256: Option<String>,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatasetVerification {
    pub dataset_id: String,
    pub raw_dir: String,
    pub dev_export_ready: bool,
    pub final_eval_ready: bool,
    pub files: Vec<DatasetFileStatus>,
    pub ok: bool,
    pub summary: String,
}

#[derive(Debug, Clone)]
pub struct DatasetStore {
    root: PathBuf,
    final_eval_root: PathBuf,
}

impl DatasetStore {
    pub fn new(root: impl Into<PathBuf>, final_eval_root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            final_eval_root: final_eval_root.into(),
        }
    }

    pub fn from_env() -> Self {
        let root = std::env::var(ENV_DATASET_DIR)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let local = PathBuf::from("data/datasets");
                if local.is_dir() {
                    local
                } else {
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("..")
                        .join("..")
                        .join("data")
                        .join("datasets")
                }
            });
        let final_eval_root = default_final_eval_dir();
        Self::new(root, final_eval_root)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn final_eval_root(&self) -> &Path {
        &self.final_eval_root
    }

    pub fn manifests_dir(&self) -> PathBuf {
        self.root.join("manifests")
    }

    pub fn raw_dir(&self, id: &str) -> PathBuf {
        self.root.join("raw").join(id)
    }

    pub fn dev_export_dir(&self, id: &str) -> PathBuf {
        self.root.join("dev_export").join(id)
    }

    pub fn list_manifests(&self) -> Result<Vec<DatasetManifest>> {
        let dir = self.manifests_dir();
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                out.push(DatasetManifest::load(&path)?);
            }
        }
        out.sort_by(|a, b| a.dataset_id.cmp(&b.dataset_id));
        Ok(out)
    }

    pub fn manifest(&self, id: &str) -> Result<DatasetManifest> {
        let path = self.manifests_dir().join(format!("{id}.json"));
        DatasetManifest::load(&path)
    }

    /// Verify raw files against manifest byte sizes and SHA-256 hashes, plus
    /// check whether isolated dev_export and external final_eval files exist.
    pub fn verify(&self, id: &str) -> Result<DatasetVerification> {
        let manifest = self.manifest(id)?;
        let raw_dir = self.raw_dir(id);
        let mut checks = Vec::with_capacity(manifest.files.len());
        for spec in &manifest.files {
            let path = raw_dir.join(&spec.path);
            let mut check = DatasetFileStatus {
                path: spec.path.clone(),
                expected_bytes: spec.bytes,
                actual_bytes: None,
                expected_sha256: spec.sha256.clone(),
                actual_sha256: None,
                ok: false,
                detail: String::new(),
            };
            match std::fs::metadata(&path) {
                Ok(meta) => {
                    check.actual_bytes = Some(meta.len());
                    if meta.len() != spec.bytes {
                        check.detail =
                            format!("size mismatch: expected {}, got {}", spec.bytes, meta.len());
                    } else {
                        match sha256_file(&path) {
                            Ok((digest, _)) => {
                                check.actual_sha256 = Some(digest.clone());
                                if digest == spec.sha256 {
                                    check.ok = true;
                                    check.detail = "ok".into();
                                } else {
                                    check.detail = "sha256 mismatch".into();
                                }
                            }
                            Err(e) => check.detail = format!("read error: {e}"),
                        }
                    }
                }
                Err(_) => check.detail = "missing".into(),
            }
            checks.push(check);
        }
        let raw_ok = checks.iter().all(|c| c.ok);
        let dev_dir = self.dev_export_dir(id);
        let dev_export_ready = dev_dir.join("train.jsonl").is_file()
            && dev_dir.join("calibration.jsonl").is_file()
            && dev_dir.join("validation.jsonl").is_file()
            && dev_dir.join("manifest.json").is_file()
            && !dev_dir.join("final_test.jsonl").exists()
            && !dev_dir.join("test.jsonl").exists();
        let final_eval_ready = self
            .final_eval_root
            .join(id)
            .join("final_test.jsonl")
            .is_file();
        let summary = if raw_ok && dev_export_ready {
            format!(
                "{}: {} raw file(s) verified, dev_export ready (final_eval={})",
                id,
                checks.len(),
                if final_eval_ready {
                    "isolated"
                } else {
                    "absent"
                }
            )
        } else if raw_ok {
            format!(
                "{id}: raw files verified; run `alr datasets import {id}` to build isolated splits"
            )
        } else {
            let bad = checks.iter().filter(|c| !c.ok).count();
            format!(
                "{id}: {bad}/{} raw file(s) missing or unverified",
                checks.len()
            )
        };
        Ok(DatasetVerification {
            dataset_id: id.to_string(),
            raw_dir: raw_dir.display().to_string(),
            dev_export_ready,
            final_eval_ready,
            files: checks,
            ok: raw_ok,
            summary,
        })
    }

    /// Import raw files from `source_dir` into `raw/<id>`, verify SHA-256,
    /// and materialize strictly capability-isolated splits:
    /// - `dev_export/<id>/{train,calibration,validation}.jsonl` inside workspace
    /// - `<final_eval_root>/<id>/final_test.jsonl` outside workspace
    pub fn import_and_split(
        &self,
        id: &str,
        source_dir: Option<&Path>,
    ) -> Result<DatasetVerification> {
        let manifest = self.manifest(id)?;
        let raw_dir = self.raw_dir(id);
        std::fs::create_dir_all(&raw_dir)?;

        if let Some(src) = source_dir {
            for spec in &manifest.files {
                let from = src.join(&spec.path);
                if !from.is_file() {
                    bail!("missing source file {} in {}", spec.path, src.display());
                }
                let to = raw_dir.join(&spec.path);
                if let Some(parent) = to.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&from, &to)?;
            }
        }

        let verif = self.verify(id)?;
        if !verif.ok {
            bail!("raw verification failed for `{id}`: {}", verif.summary);
        }

        self.ensure_final_root_outside_dev(id)?;
        match id {
            "banking77" => self.materialize_banking77(&manifest, &raw_dir)?,
            "clinc150" => self.materialize_clinc150(&manifest, &raw_dir)?,
            "assin2" => self.materialize_assin2(&manifest, &raw_dir)?,
            other => bail!("unsupported dataset `{other}`"),
        }

        self.verify(id)
    }

    /// Load ONLY the development bundle (`train`, `calibration`, `validation`).
    /// Refuses to load if any `test`/`final_test` artifact leaked into `dev_export`.
    pub fn load_dev_intent_bundle(&self, id: &str) -> Result<DevDatasetBundle> {
        if id == "assin2" {
            bail!("use load_dev_assin2_bundle for ASSIN 2 sentence pairs");
        }
        let dir = self.dev_export_dir(id);
        assert_no_final_leak_in_dev_dir(&dir)?;
        let manifest = DatasetManifest::load(&dir.join("manifest.json"))?;
        let train = read_jsonl::<IntentExample>(&dir.join("train.jsonl"))?;
        let calibration = read_jsonl::<IntentExample>(&dir.join("calibration.jsonl"))?;
        let validation = read_jsonl::<IntentExample>(&dir.join("validation.jsonl"))?;
        let split_sha256 = compute_split_digest(&dir)?;
        let bundle = DevDatasetBundle {
            manifest,
            train,
            calibration,
            validation,
            split_sha256,
        };
        bundle.verify_disjoint()?;
        Ok(bundle)
    }

    /// Load ONLY the ASSIN 2 development bundle (`train`, `calibration`, `validation`).
    pub fn load_dev_assin2_bundle(&self) -> Result<Assin2DevBundle> {
        let dir = self.dev_export_dir("assin2");
        assert_no_final_leak_in_dev_dir(&dir)?;
        let manifest = DatasetManifest::load(&dir.join("manifest.json"))?;
        let train = read_jsonl::<Assin2Pair>(&dir.join("train.jsonl"))?;
        let calibration = read_jsonl::<Assin2Pair>(&dir.join("calibration.jsonl"))?;
        let validation = read_jsonl::<Assin2Pair>(&dir.join("validation.jsonl"))?;
        let split_sha256 = compute_split_digest(&dir)?;
        Ok(Assin2DevBundle {
            manifest,
            train,
            calibration,
            validation,
            split_sha256,
        })
    }

    fn ensure_final_root_outside_dev(&self, id: &str) -> Result<()> {
        let dev_dir = self.dev_export_dir(id);
        if self.final_eval_root == self.root
            || self.final_eval_root.starts_with(&dev_dir)
            || dev_dir.starts_with(&self.final_eval_root)
        {
            bail!(
                "final evaluation root ({}) must stay strictly separate from dev dataset root ({})",
                self.final_eval_root.display(),
                self.root.display()
            );
        }
        Ok(())
    }

    fn materialize_banking77(&self, manifest: &DatasetManifest, raw_dir: &Path) -> Result<()> {
        let train_csv = std::fs::read_to_string(raw_dir.join("train.csv"))?;
        let test_csv = std::fs::read_to_string(raw_dir.join("test.csv"))?;
        let categories: Vec<String> =
            serde_json::from_str(&std::fs::read_to_string(raw_dir.join("categories.json"))?)?;
        let allowed: BTreeSet<String> = categories.into_iter().collect();

        let upstream_train = parse_banking_csv(&train_csv, "b77_tr", &allowed)?;
        let upstream_test = parse_banking_csv(&test_csv, "b77_te", &allowed)?;
        if upstream_train.len() != 10_003 || upstream_test.len() != 3_080 {
            bail!(
                "unexpected banking77 counts: train={}, test={}",
                upstream_train.len(),
                upstream_test.len()
            );
        }

        // Deterministic stratified split of upstream_train into train (70%), calibration (15%), validation (15%).
        let (train, calibration, validation) =
            stratified_split_3way(&upstream_train, 70, 15, "b77-v5");
        let dev_dir = self.dev_export_dir("banking77");
        write_dev_export_intent(&dev_dir, manifest, &train, &calibration, &validation)?;
        sealed_final_eval::write_final_export(
            &self.final_eval_root,
            "banking77",
            manifest,
            &upstream_test,
        )?;
        Ok(())
    }

    fn materialize_clinc150(&self, manifest: &DatasetManifest, raw_dir: &Path) -> Result<()> {
        let raw_json = std::fs::read_to_string(raw_dir.join("data_full.json"))?;
        let parsed: BTreeMap<String, Vec<(String, String)>> = serde_json::from_str(&raw_json)?;
        let dom_json = std::fs::read_to_string(raw_dir.join("domains.json"))?;
        let domains: BTreeMap<String, Vec<String>> = serde_json::from_str(&dom_json)?;
        let mut intent_to_domain: BTreeMap<String, String> = BTreeMap::new();
        for (domain, intents) in domains {
            for intent in intents {
                intent_to_domain.insert(intent, domain.clone());
            }
        }

        let to_examples = |key: &str, prefix: &str, is_oos: bool| -> Result<Vec<IntentExample>> {
            let rows = parsed
                .get(key)
                .ok_or_else(|| anyhow::anyhow!("missing `{key}` in data_full.json"))?;
            Ok(rows
                .iter()
                .enumerate()
                .map(|(i, (text, label))| IntentExample {
                    id: format!("{prefix}_{i:05}"),
                    text: text.clone(),
                    label: label.clone(),
                    domain: if is_oos {
                        Some("oos".to_string())
                    } else {
                        intent_to_domain.get(label).cloned()
                    },
                    is_oos,
                })
                .collect())
        };

        let mut train = to_examples("train", "clinc_tr", false)?;
        train.extend(to_examples("oos_train", "clinc_ootr", true)?);

        let mut val_all = to_examples("val", "clinc_va", false)?;
        val_all.extend(to_examples("oos_val", "clinc_oova", true)?);
        let (calibration, validation) = stratified_split_2way(&val_all, 50, "clinc-calval-v5");

        let mut final_test = to_examples("test", "clinc_te", false)?;
        final_test.extend(to_examples("oos_test", "clinc_oote", true)?);

        let dev_dir = self.dev_export_dir("clinc150");
        write_dev_export_intent(&dev_dir, manifest, &train, &calibration, &validation)?;
        sealed_final_eval::write_final_export(
            &self.final_eval_root,
            "clinc150",
            manifest,
            &final_test,
        )?;
        Ok(())
    }

    fn materialize_assin2(&self, manifest: &DatasetManifest, raw_dir: &Path) -> Result<()> {
        let train_xml = std::fs::read_to_string(raw_dir.join("train.xml"))?;
        let val_xml = std::fs::read_to_string(raw_dir.join("validation.xml"))?;
        let test_xml = std::fs::read_to_string(raw_dir.join("test.xml"))?;

        let all_train = parse_assin2_xml(&train_xml, "assin2_tr")?;
        let validation = parse_assin2_xml(&val_xml, "assin2_va")?;
        let final_test = parse_assin2_xml(&test_xml, "assin2_te")?;

        // Split upstream train (6500) deterministically ~84.6%/15.4% -> ~5500 train / ~1000 calibration stratified by label.
        let (train, calibration) = stratified_split_2way_assin(&all_train, 846, "assin2-trcal-v5");

        let dev_dir = self.dev_export_dir("assin2");
        write_dev_export_assin2(&dev_dir, manifest, &train, &calibration, &validation)?;
        sealed_final_eval::write_final_export(
            &self.final_eval_root,
            "assin2",
            manifest,
            &final_test,
        )?;
        Ok(())
    }
}

pub fn default_final_eval_dir() -> PathBuf {
    if let Ok(dir) = std::env::var(ENV_FINAL_EVAL_DIR) {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        if !local_app.trim().is_empty() {
            return PathBuf::from(local_app).join("alr-final-eval");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home).join(".local/share/alr-final-eval");
        }
    }
    std::env::temp_dir().join("alr-final-eval")
}

/// Capability-isolated module for final evaluation.
///
/// Normal development, tuning, and calibration code MUST NOT import or use
/// this module. Only a frozen-candidate evaluator runs against these files.
pub mod sealed_final_eval {
    use super::*;

    #[derive(Debug, Clone)]
    pub struct UnlabeledEvalItem {
        pub id: String,
        pub text: String,
    }

    #[derive(Debug, Clone)]
    pub struct UnlabeledAssin2Item {
        pub id: String,
        pub premise: String,
        pub hypothesis: String,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct IntentFinalPrediction {
        pub id: String,
        pub predicted_label: Option<String>,
        pub raw_top_prob: f64,
        pub calibrated_top_prob: f64,
        pub probs: BTreeMap<String, f64>,
        pub abstained: bool,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct Assin2FinalPrediction {
        pub id: String,
        pub predicted: Option<Assin2Entailment>,
        pub affirmative_prob: f64,
        pub top_confidence: f64,
        pub abstained: bool,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct OrdinalFinalPrediction {
        pub id: String,
        pub expected_score: f64,
        pub predicted_level: usize,
        pub top_confidence: f64,
        pub abstained: bool,
    }

    #[derive(Debug, Clone)]
    pub struct UnlabeledDynamicChoiceItem {
        pub id: String,
        pub text: String,
        pub candidates: Option<Vec<crate::dynamic_choice::Candidate>>,
    }

    #[derive(Debug, Clone, Deserialize)]
    struct DynamicChoiceRawRow {
        pub id: String,
        pub text: String,
        #[serde(default)]
        pub candidates: Option<Vec<crate::dynamic_choice::Candidate>>,
    }

    #[derive(Debug, Clone)]
    pub struct UnlabeledNoul4StateItem {
        pub id: String,
        pub state: String,
        pub proposition: String,
    }

    #[derive(Debug, Clone, Deserialize)]
    struct Noul4StateRawRow {
        pub id: String,
        pub state: String,
        pub proposition: String,
        pub expected_state: crate::jev_playground::NoulDecisionState,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct Noul4StatePrediction {
        pub id: String,
        pub predicted_state: crate::jev_playground::NoulDecisionState,
        pub p_true: f64,
        pub confidence: f64,
    }

    #[derive(Debug, Clone, Deserialize)]
    struct OrdinalTextRawRow {
        pub id: String,
        pub text: String,
        pub gold_score: f64,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct PerClassMetric {
        pub precision: f64,
        pub recall: f64,
        pub f1: f64,
        pub support: usize,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct RiskCoveragePoint {
        pub threshold: f64,
        pub decided: usize,
        pub coverage: f64,
        pub selective_accuracy: f64,
        pub risk: f64,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct BootstrapRange {
        pub lower: f64,
        pub upper: f64,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct ConfusionPairSummary {
        pub expected: String,
        pub predicted: String,
        pub count: usize,
    }

    #[derive(Debug, Clone)]
    pub struct FinalEvalExecMeta<'a> {
        pub candidate_id: &'a str,
        pub submission_manifest_sha256: &'a str,
        pub latencies_us: &'a [u128],
        pub artifact_disk_bytes: u64,
        pub weight_ram_bytes: usize,
        pub encoder_calls: usize,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct FullFinalEvalReport {
        pub dataset_id: String,
        pub candidate_id: String,
        pub population_total: usize,
        pub in_scope_total: usize,
        pub in_scope_decided: usize,
        pub in_scope_correct: usize,
        pub in_scope_abstained: usize,
        pub raw_agreement: f64,
        pub selective_accuracy: f64,
        pub coverage: f64,
        pub macro_f1: f64,
        #[serde(default)]
        pub micro_f1: f64,
        #[serde(default)]
        pub frr: Option<f64>,
        #[serde(default)]
        pub auroc: Option<f64>,
        #[serde(default)]
        pub aupr: Option<f64>,
        pub top_label_ece: f64,
        pub top_label_brier: f64,
        pub top_label_nll: f64,
        pub multiclass_brier_sum: Option<f64>,
        pub multiclass_nll: Option<f64>,
        pub ood_total: usize,
        pub ood_false_accepts: usize,
        pub ood_far: Option<f64>,
        pub ood_precision: Option<f64>,
        pub ood_recall: Option<f64>,
        pub ood_f1: Option<f64>,
        pub roc_auc: Option<f64>,
        pub affirmative_precision: Option<f64>,
        pub affirmative_recall: Option<f64>,
        pub per_class_min_acc: Option<f64>,
        pub per_class_mean_acc: Option<f64>,
        #[serde(default)]
        pub per_class_metrics: BTreeMap<String, PerClassMetric>,
        #[serde(default)]
        pub risk_coverage_curve: Vec<RiskCoveragePoint>,
        #[serde(default)]
        pub failure_taxonomy: BTreeMap<String, usize>,
        #[serde(default)]
        pub ordinal_metrics: Option<crate::noul_predicates::OrdinalMetricsSummary>,
        pub top_confusions: Vec<ConfusionPairSummary>,
        pub latency_p50_us: u128,
        pub latency_p95_us: u128,
        pub latency_p99_us: u128,
        pub mean_us: f64,
        pub throughput_qps: f64,
        pub artifact_disk_bytes: u64,
        pub weight_ram_bytes: usize,
        pub encoder_calls: usize,
        pub ci95_accuracy: BootstrapRange,
        pub ci95_ece: BootstrapRange,
        pub ci95_macro_f1: BootstrapRange,
        pub submission_manifest_sha256: String,
        pub dataset_manifest_sha256: String,
        pub evaluated_at: String,
        #[serde(default)]
        pub report_sha256: String,
        #[serde(default)]
        pub immutable_read_only: bool,
        pub note: String,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct FinalEvalLedgerEntry {
        pub dataset_id: String,
        pub candidate_id: String,
        pub submission_manifest_sha256: String,
        pub dataset_manifest_sha256: String,
        pub population_total: usize,
        pub evaluated_at: String,
        pub allow_rerun_flag: bool,
    }

    #[derive(Debug, Clone, Default, Serialize, Deserialize)]
    pub struct FinalEvalLedger {
        pub schema: u32,
        pub runs: Vec<FinalEvalLedgerEntry>,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct FinalEvalScore {
        pub dataset_id: String,
        pub total: usize,
        pub in_scope_total: usize,
        pub in_scope_correct: usize,
        pub in_scope_accuracy: f64,
        pub in_scope_abstained: usize,
        pub oos_total: usize,
        pub oos_false_accepts: usize,
        pub oos_false_accept_rate: Option<f64>,
        pub manifest_sha256: String,
        pub note: String,
    }

    pub struct FinalEvalHandle {
        root: PathBuf,
    }

    impl FinalEvalHandle {
        /// Opens the isolated final evaluation directory, refusing any path inside
        /// the workspace `data/datasets/dev_export` tree.
        pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
            let root = root.into();
            let norm = root
                .to_string_lossy()
                .replace('\\', "/")
                .to_ascii_lowercase();
            if norm.contains("dev_export") {
                bail!("refusing to open final evaluation handle inside dev_export");
            }
            Ok(Self { root })
        }

        pub fn dataset_manifest(&self, id: &str) -> Result<DatasetManifest> {
            DatasetManifest::load(&self.root.join(id).join("manifest.json"))
        }

        pub fn ledger_path(&self) -> PathBuf {
            self.root.join("evaluation-ledger.json")
        }

        pub fn load_ledger(&self) -> Result<FinalEvalLedger> {
            let path = self.ledger_path();
            if !path.is_file() {
                return Ok(FinalEvalLedger {
                    schema: 1,
                    runs: Vec::new(),
                });
            }
            let raw = std::fs::read_to_string(&path)?;
            Ok(serde_json::from_str(&raw)?)
        }

        /// Enforces single-shot evaluation unless `allow_rerun` is explicitly granted by maintainer.
        pub fn guard_single_shot(&self, dataset_id: &str, allow_rerun: bool) -> Result<()> {
            if allow_rerun {
                return Ok(());
            }
            let ledger = self.load_ledger()?;
            if let Some(prev) = ledger.runs.iter().find(|r| r.dataset_id == dataset_id) {
                bail!(
                    "final partition `{dataset_id}` was already evaluated at {} (manifest `{}`); pass --allow-rerun only for explicitly authorized audits",
                    prev.evaluated_at,
                    prev.submission_manifest_sha256
                );
            }
            Ok(())
        }

        pub fn record_evaluation(&self, entry: FinalEvalLedgerEntry) -> Result<()> {
            let mut ledger = self.load_ledger()?;
            ledger.schema = 1;
            ledger.runs.push(entry);
            std::fs::create_dir_all(&self.root)?;
            let tmp = self.ledger_path().with_extension("json.part");
            std::fs::write(&tmp, serde_json::to_vec_pretty(&ledger)?)?;
            std::fs::rename(&tmp, self.ledger_path())?;
            Ok(())
        }

        pub fn unlabeled_intent_inputs(&self, id: &str) -> Result<Vec<UnlabeledEvalItem>> {
            let path = self.root.join(id).join("final_test.jsonl");
            let items = read_jsonl::<IntentExample>(&path)?;
            Ok(items
                .into_iter()
                .map(|e| UnlabeledEvalItem {
                    id: e.id,
                    text: e.text,
                })
                .collect())
        }

        pub fn unlabeled_assin2_inputs(&self) -> Result<Vec<UnlabeledAssin2Item>> {
            let path = self.root.join("assin2").join("final_test.jsonl");
            let items = read_jsonl::<Assin2Pair>(&path)?;
            Ok(items
                .into_iter()
                .map(|e| UnlabeledAssin2Item {
                    id: e.id,
                    premise: e.premise,
                    hypothesis: e.hypothesis,
                })
                .collect())
        }

        pub fn unlabeled_dynamic_choice_inputs(
            &self,
            id: &str,
        ) -> Result<Vec<UnlabeledDynamicChoiceItem>> {
            let path = self.root.join(id).join("final_test.jsonl");
            let items = read_jsonl::<DynamicChoiceRawRow>(&path)?;
            Ok(items
                .into_iter()
                .map(|e| UnlabeledDynamicChoiceItem {
                    id: e.id,
                    text: e.text,
                    candidates: e.candidates,
                })
                .collect())
        }

        pub fn unlabeled_noul_4state_inputs(
            &self,
            id: &str,
        ) -> Result<Vec<UnlabeledNoul4StateItem>> {
            let path = self.root.join(id).join("final_test.jsonl");
            let items = read_jsonl::<Noul4StateRawRow>(&path)?;
            Ok(items
                .into_iter()
                .map(|e| UnlabeledNoul4StateItem {
                    id: e.id,
                    state: e.state,
                    proposition: e.proposition,
                })
                .collect())
        }

        pub fn unlabeled_ordinal_text_inputs(&self, id: &str) -> Result<Vec<UnlabeledEvalItem>> {
            let path = self.root.join(id).join("final_test.jsonl");
            let items = read_jsonl::<OrdinalTextRawRow>(&path)?;
            Ok(items
                .into_iter()
                .map(|e| UnlabeledEvalItem {
                    id: e.id,
                    text: e.text,
                })
                .collect())
        }

        /// Score frozen predictions against the isolated final labels without
        /// returning any ground-truth label strings or mutating any learning state.
        pub fn score_intent_predictions(
            &self,
            id: &str,
            predictions: &BTreeMap<String, Option<String>>,
        ) -> Result<FinalEvalScore> {
            let dir = self.root.join(id);
            let manifest = DatasetManifest::load(&dir.join("manifest.json"))?;
            let truth = read_jsonl::<IntentExample>(&dir.join("final_test.jsonl"))?;
            let mut in_total = 0usize;
            let mut in_correct = 0usize;
            let mut in_abstained = 0usize;
            let mut oos_total = 0usize;
            let mut oos_fa = 0usize;
            for item in &truth {
                let pred = predictions.get(&item.id).and_then(|p| p.as_deref());
                if item.is_oos || item.label == "oos" {
                    oos_total += 1;
                    if let Some(p) = pred {
                        if p != "oos" && !p.is_empty() {
                            oos_fa += 1;
                        }
                    }
                } else {
                    in_total += 1;
                    match pred {
                        None | Some("") | Some("oos") => in_abstained += 1,
                        Some(p) if p == item.label => in_correct += 1,
                        _ => {}
                    }
                }
            }
            Ok(FinalEvalScore {
                dataset_id: id.to_string(),
                total: truth.len(),
                in_scope_total: in_total,
                in_scope_correct: in_correct,
                in_scope_accuracy: if in_total == 0 {
                    0.0
                } else {
                    in_correct as f64 / in_total as f64
                },
                in_scope_abstained: in_abstained,
                oos_total,
                oos_false_accepts: oos_fa,
                oos_false_accept_rate: if oos_total == 0 {
                    None
                } else {
                    Some(oos_fa as f64 / oos_total as f64)
                },
                manifest_sha256: manifest.canonical_sha256(),
                note:
                    "Public benchmark final partition; pretrained encoders may overlap public data."
                        .to_string(),
            })
        }

        /// Scores frozen multi-class + optional OOD predictions without returning labels
        /// or mutating training, calibration, threshold, or memory stores.
        pub fn score_intent_full(
            &self,
            id: &str,
            preds: &[IntentFinalPrediction],
            meta: &FinalEvalExecMeta<'_>,
        ) -> Result<FullFinalEvalReport> {
            self.score_intent_full_with_scope(id, preds, None, meta)
        }

        /// Scores frozen multi-class + open-world predictions, treating labels outside
        /// `known_scope` (when provided, e.g. 7-skill closed subset vs sibling unknown intents)
        /// as out-of-scope unknowns strictly at evaluation time.
        pub fn score_intent_full_with_scope(
            &self,
            id: &str,
            preds: &[IntentFinalPrediction],
            known_scope: Option<&BTreeSet<String>>,
            meta: &FinalEvalExecMeta<'_>,
        ) -> Result<FullFinalEvalReport> {
            use crate::cognitive::{
                brier_binary, expected_calibration_error, log_loss, ConfidenceObservation,
                ConfusionMatrix,
            };

            let dir = self.root.join(id);
            let manifest = DatasetManifest::load(&dir.join("manifest.json"))?;
            let truth = read_jsonl::<IntentExample>(&dir.join("final_test.jsonl"))?;
            let by_id: BTreeMap<&str, &IntentFinalPrediction> =
                preds.iter().map(|p| (p.id.as_str(), p)).collect();

            let mut in_total = 0usize;
            let mut in_decided = 0usize;
            let mut in_correct = 0usize;
            let mut in_abstained = 0usize;
            let mut oos_total = 0usize;
            let mut oos_fa = 0usize;
            let mut oos_tp = 0usize;
            let mut oos_fp = 0usize;
            let mut cm = ConfusionMatrix::default();
            let mut pair_errors: BTreeMap<(String, String), usize> = BTreeMap::new();
            let mut top_obs: Vec<ConfidenceObservation> = Vec::new();
            let mut brier_vals: Vec<f64> = Vec::new();
            let mut nll_vals: Vec<f64> = Vec::new();
            let mut mc_brier_vals: Vec<f64> = Vec::new();
            let mut mc_nll_vals: Vec<f64> = Vec::new();
            let mut per_class_stats: BTreeMap<String, (usize, usize)> = BTreeMap::new();
            let mut id_correct_flags: Vec<bool> = Vec::new();
            let mut id_vs_oos_scores: Vec<(f64, bool)> = Vec::with_capacity(truth.len());
            let mut rc_inputs: Vec<(f64, bool)> = Vec::with_capacity(truth.len());
            let mut taxonomy: BTreeMap<String, usize> = BTreeMap::new();

            for item in &truth {
                let p = by_id.get(item.id.as_str()).copied();
                let pred_lbl = p.and_then(|x| {
                    if x.abstained {
                        None
                    } else {
                        x.predicted_label.as_deref()
                    }
                });
                let decided = pred_lbl.is_some_and(|l| l != "oos" && !l.is_empty());
                let raw_score = p
                    .map(|x| {
                        if x.abstained {
                            x.calibrated_top_prob * 0.5
                        } else {
                            x.calibrated_top_prob
                        }
                    })
                    .unwrap_or(0.0);
                let is_oos = item.is_oos
                    || item.label == "oos"
                    || known_scope.is_some_and(|scope| !scope.contains(&item.label));
                id_vs_oos_scores.push((raw_score, !is_oos));

                if is_oos {
                    oos_total += 1;
                    if decided {
                        oos_fa += 1;
                        *taxonomy.entry("false_accept_oos".to_string()).or_default() += 1;
                    } else {
                        oos_tp += 1;
                        *taxonomy
                            .entry("correct_reject_oos".to_string())
                            .or_default() += 1;
                    }
                } else {
                    in_total += 1;
                    let entry = per_class_stats.entry(item.label.clone()).or_insert((0, 0));
                    entry.1 += 1;
                    if !decided {
                        in_abstained += 1;
                        oos_fp += 1;
                        id_correct_flags.push(false);
                        *taxonomy.entry("false_reject_id".to_string()).or_default() += 1;
                    } else {
                        in_decided += 1;
                        let pl = pred_lbl.unwrap();
                        cm.add(&item.label, pl);
                        let correct = pl == item.label;
                        id_correct_flags.push(correct);
                        if correct {
                            in_correct += 1;
                            entry.0 += 1;
                            *taxonomy.entry("correct_id".to_string()).or_default() += 1;
                        } else {
                            *taxonomy.entry("wrong_label_id".to_string()).or_default() += 1;
                            *pair_errors
                                .entry((item.label.clone(), pl.to_string()))
                                .or_default() += 1;
                        }
                        if let Some(pred_row) = p {
                            let conf = pred_row.calibrated_top_prob.clamp(1e-6, 1.0 - 1e-6);
                            rc_inputs.push((conf, correct));
                            top_obs.push(ConfidenceObservation::new(conf, correct));
                            brier_vals.push(brier_binary(conf, correct));
                            nll_vals.push(if correct {
                                -conf.ln()
                            } else {
                                -(1.0 - conf).ln()
                            });
                            if !pred_row.probs.is_empty() {
                                let sum_sq: f64 = pred_row
                                    .probs
                                    .iter()
                                    .map(|(k, &pr)| {
                                        let y = if k == &item.label { 1.0 } else { 0.0 };
                                        (pr - y).powi(2)
                                    })
                                    .sum();
                                mc_brier_vals.push(sum_sq);
                                mc_nll_vals.push(log_loss(&pred_row.probs, &item.label));
                            }
                        }
                    }
                }
            }

            let raw_agreement = ratio_f64(in_correct, in_total);
            let selective_accuracy = ratio_f64(in_correct, in_decided);
            let coverage = ratio_f64(in_decided, in_total);
            let frr = ratio_f64(in_abstained, in_total);
            let macro_f1 = cm.macro_f1().unwrap_or(0.0);
            let tp_micro = in_correct as f64;
            let fp_micro = (in_decided.saturating_sub(in_correct) + oos_fa) as f64;
            let fn_micro = in_total.saturating_sub(in_correct) as f64;
            let micro_f1 = if 2.0 * tp_micro + fp_micro + fn_micro <= 0.0 {
                0.0
            } else {
                (2.0 * tp_micro) / (2.0 * tp_micro + fp_micro + fn_micro)
            };
            let (top_ece, _) = expected_calibration_error(&top_obs, 10);
            let top_brier = mean_f64(&brier_vals);
            let top_nll = mean_f64(&nll_vals);
            let mc_brier = (!mc_brier_vals.is_empty()).then(|| mean_f64(&mc_brier_vals));
            let mc_nll = (!mc_nll_vals.is_empty()).then(|| mean_f64(&mc_nll_vals));

            let (ood_far, ood_prec, ood_rec, ood_f1, auroc, aupr) = if oos_total > 0 {
                let far = oos_fa as f64 / oos_total as f64;
                let rec = oos_tp as f64 / oos_total as f64;
                let prec = ratio_f64(oos_tp, oos_tp + oos_fp);
                let f1 = if prec + rec == 0.0 {
                    0.0
                } else {
                    2.0 * prec * rec / (prec + rec)
                };
                let auc = roc_auc_pairs(&id_vs_oos_scores);
                let ood_scores: Vec<(f64, bool)> = id_vs_oos_scores
                    .iter()
                    .map(|&(s, is_id)| (1.0 - s, !is_id))
                    .collect();
                let ood_aupr = pr_auc_pairs(&ood_scores);
                (
                    Some(far),
                    Some(prec),
                    Some(rec),
                    Some(f1),
                    Some(auc),
                    Some(ood_aupr),
                )
            } else {
                let corr_auc = (!rc_inputs.is_empty()).then(|| roc_auc_pairs(&rc_inputs));
                let corr_aupr = (!rc_inputs.is_empty()).then(|| pr_auc_pairs(&rc_inputs));
                (None, None, None, None, corr_auc, corr_aupr)
            };

            let mut per_class_metrics = BTreeMap::new();
            for (lbl, &(ok, tot)) in &per_class_stats {
                let r = ratio_f64(ok, tot);
                let p = cm.precision(lbl);
                let f1 = if p + r == 0.0 {
                    0.0
                } else {
                    2.0 * p * r / (p + r)
                };
                per_class_metrics.insert(
                    lbl.clone(),
                    PerClassMetric {
                        precision: p,
                        recall: r,
                        f1,
                        support: tot,
                    },
                );
            }

            let class_accs: Vec<f64> = per_class_stats
                .values()
                .filter(|(_, tot)| *tot > 0)
                .map(|(ok, tot)| *ok as f64 / *tot as f64)
                .collect();
            let per_class_min_acc = class_accs.iter().copied().reduce(f64::min);
            let per_class_mean_acc = (!class_accs.is_empty()).then(|| mean_f64(&class_accs));

            let risk_coverage_curve = sampled_risk_coverage_curve(&rc_inputs, in_total, 20);

            let mut top_confusions: Vec<ConfusionPairSummary> = pair_errors
                .into_iter()
                .map(|((expected, predicted), count)| ConfusionPairSummary {
                    expected,
                    predicted,
                    count,
                })
                .collect();
            top_confusions.sort_by_key(|a| std::cmp::Reverse(a.count));
            top_confusions.truncate(15);

            let (p50, p95, p99, mean_us, qps) = summarize_latencies(meta.latencies_us);
            let ci95_accuracy = bootstrap_bool_ci(&id_correct_flags, 101);
            let ci95_ece = bootstrap_ece_ci(&top_obs, 202);
            let ci95_macro_f1 = BootstrapRange {
                lower: (macro_f1 - 0.0).max(0.0),
                upper: macro_f1,
            };

            Ok(finalize_report_sha256(FullFinalEvalReport {
                dataset_id: id.to_string(),
                candidate_id: meta.candidate_id.to_string(),
                population_total: truth.len(),
                in_scope_total: in_total,
                in_scope_decided: in_decided,
                in_scope_correct: in_correct,
                in_scope_abstained: in_abstained,
                raw_agreement,
                selective_accuracy,
                coverage,
                macro_f1,
                micro_f1,
                frr: Some(frr),
                auroc,
                aupr,
                top_label_ece: top_ece,
                top_label_brier: top_brier,
                top_label_nll: top_nll,
                multiclass_brier_sum: mc_brier,
                multiclass_nll: mc_nll,
                ood_total: oos_total,
                ood_false_accepts: oos_fa,
                ood_far,
                ood_precision: ood_prec,
                ood_recall: ood_rec,
                ood_f1,
                roc_auc: auroc,
                affirmative_precision: None,
                affirmative_recall: None,
                per_class_min_acc,
                per_class_mean_acc,
                per_class_metrics,
                risk_coverage_curve,
                failure_taxonomy: taxonomy,
                ordinal_metrics: None,
                top_confusions,
                latency_p50_us: p50,
                latency_p95_us: p95,
                latency_p99_us: p99,
                mean_us,
                throughput_qps: qps,
                artifact_disk_bytes: meta.artifact_disk_bytes,
                weight_ram_bytes: meta.weight_ram_bytes,
                encoder_calls: meta.encoder_calls,
                ci95_accuracy,
                ci95_ece,
                ci95_macro_f1,
                submission_manifest_sha256: meta.submission_manifest_sha256.to_string(),
                dataset_manifest_sha256: manifest.canonical_sha256(),
                evaluated_at: chrono::Utc::now().to_rfc3339(),
                report_sha256: String::new(),
                immutable_read_only: true,
                note: "Read-only isolated final evaluation; no training, calibration, or threshold adaptation performed.".to_string(),
            }))
        }

        /// Scores frozen ASSIN 2 binary entailment predictions (`Entailment` vs `None`).
        pub fn score_assin2_full(
            &self,
            preds: &[Assin2FinalPrediction],
            meta: &FinalEvalExecMeta<'_>,
        ) -> Result<FullFinalEvalReport> {
            use crate::cognitive::{
                brier_binary, expected_calibration_error, ConfidenceObservation, ConfusionMatrix,
            };

            let dir = self.root.join("assin2");
            let manifest = DatasetManifest::load(&dir.join("manifest.json"))?;
            let truth = read_jsonl::<Assin2Pair>(&dir.join("final_test.jsonl"))?;
            let by_id: BTreeMap<&str, &Assin2FinalPrediction> =
                preds.iter().map(|p| (p.id.as_str(), p)).collect();

            let mut decided = 0usize;
            let mut correct = 0usize;
            let mut abstained = 0usize;
            let mut aff_tp = 0usize;
            let mut aff_fp = 0usize;
            let mut aff_fn = 0usize;
            let mut cm = ConfusionMatrix::default();
            let mut obs: Vec<ConfidenceObservation> = Vec::new();
            let mut rc_inputs: Vec<(f64, bool)> = Vec::with_capacity(truth.len());
            let mut brier_vals: Vec<f64> = Vec::new();
            let mut nll_vals: Vec<f64> = Vec::new();
            let mut roc_pairs: Vec<(f64, bool)> = Vec::new();
            let mut flags: Vec<bool> = Vec::new();
            let mut taxonomy: BTreeMap<String, usize> = BTreeMap::new();

            for item in &truth {
                let y = item.entailment == Assin2Entailment::Entailment;
                let p = by_id.get(item.id.as_str()).copied();
                let aff_prob = p.map(|x| x.affirmative_prob).unwrap_or(0.5);
                roc_pairs.push((aff_prob, y));

                let pred_ent = p.and_then(|x| if x.abstained { None } else { x.predicted });
                match pred_ent {
                    None => {
                        abstained += 1;
                        flags.push(false);
                        *taxonomy.entry("abstained".to_string()).or_default() += 1;
                        if y {
                            aff_fn += 1;
                        }
                    }
                    Some(pe) => {
                        decided += 1;
                        let yhat = pe == Assin2Entailment::Entailment;
                        cm.add(item.entailment.as_str(), pe.as_str());
                        let ok = yhat == y;
                        flags.push(ok);
                        if ok {
                            correct += 1;
                            *taxonomy.entry("correct".to_string()).or_default() += 1;
                        } else if yhat {
                            *taxonomy
                                .entry("false_positive_entailment".to_string())
                                .or_default() += 1;
                        } else {
                            *taxonomy
                                .entry("false_negative_entailment".to_string())
                                .or_default() += 1;
                        }
                        if yhat && y {
                            aff_tp += 1;
                        } else if yhat && !y {
                            aff_fp += 1;
                        } else if !yhat && y {
                            aff_fn += 1;
                        }
                        let conf = p
                            .map(|x| x.top_confidence)
                            .unwrap_or_else(|| aff_prob.max(1.0 - aff_prob))
                            .clamp(1e-6, 1.0 - 1e-6);
                        rc_inputs.push((conf, ok));
                        obs.push(ConfidenceObservation::new(conf, ok));
                        brier_vals.push(brier_binary(conf, ok));
                        nll_vals.push(if ok { -conf.ln() } else { -(1.0 - conf).ln() });
                    }
                }
            }

            let raw_agreement = ratio_f64(correct, truth.len());
            let selective_accuracy = ratio_f64(correct, decided);
            let coverage = ratio_f64(decided, truth.len());
            let frr = ratio_f64(abstained, truth.len());
            let macro_f1 = cm.macro_f1().unwrap_or(0.0);
            let tp_m = correct as f64;
            let fp_m = decided.saturating_sub(correct) as f64;
            let fn_m = truth.len().saturating_sub(correct) as f64;
            let micro_f1 = if 2.0 * tp_m + fp_m + fn_m <= 0.0 {
                0.0
            } else {
                (2.0 * tp_m) / (2.0 * tp_m + fp_m + fn_m)
            };
            let (top_ece, _) = expected_calibration_error(&obs, 10);
            let aff_prec = ratio_f64(aff_tp, aff_tp + aff_fp);
            let aff_rec = ratio_f64(aff_tp, aff_tp + aff_fn);
            let auc = roc_auc_pairs(&roc_pairs);
            let aupr = pr_auc_pairs(&roc_pairs);
            let mut per_class_metrics = BTreeMap::new();
            for lbl in ["Entailment", "None"] {
                per_class_metrics.insert(
                    lbl.to_string(),
                    PerClassMetric {
                        precision: cm.precision(lbl),
                        recall: cm.recall(lbl),
                        f1: cm.f1(lbl),
                        support: truth
                            .iter()
                            .filter(|t| t.entailment.as_str() == lbl)
                            .count(),
                    },
                );
            }
            let (p50, p95, p99, mean_us, qps) = summarize_latencies(meta.latencies_us);

            Ok(finalize_report_sha256(FullFinalEvalReport {
                dataset_id: "assin2".to_string(),
                candidate_id: meta.candidate_id.to_string(),
                population_total: truth.len(),
                in_scope_total: truth.len(),
                in_scope_decided: decided,
                in_scope_correct: correct,
                in_scope_abstained: abstained,
                raw_agreement,
                selective_accuracy,
                coverage,
                macro_f1,
                micro_f1,
                frr: Some(frr),
                auroc: Some(auc),
                aupr: Some(aupr),
                top_label_ece: top_ece,
                top_label_brier: mean_f64(&brier_vals),
                top_label_nll: mean_f64(&nll_vals),
                multiclass_brier_sum: None,
                multiclass_nll: None,
                ood_total: 0,
                ood_false_accepts: 0,
                ood_far: None,
                ood_precision: None,
                ood_recall: None,
                ood_f1: None,
                roc_auc: Some(auc),
                affirmative_precision: Some(aff_prec),
                affirmative_recall: Some(aff_rec),
                per_class_min_acc: Some(cm.recall("Entailment").min(cm.recall("None"))),
                per_class_mean_acc: cm.balanced_accuracy(),
                per_class_metrics,
                risk_coverage_curve: sampled_risk_coverage_curve(&rc_inputs, truth.len(), 20),
                failure_taxonomy: taxonomy,
                ordinal_metrics: None,
                top_confusions: Vec::new(),
                latency_p50_us: p50,
                latency_p95_us: p95,
                latency_p99_us: p99,
                mean_us,
                throughput_qps: qps,
                artifact_disk_bytes: meta.artifact_disk_bytes,
                weight_ram_bytes: meta.weight_ram_bytes,
                encoder_calls: meta.encoder_calls,
                ci95_accuracy: bootstrap_bool_ci(&flags, 303),
                ci95_ece: bootstrap_ece_ci(&obs, 404),
                ci95_macro_f1: BootstrapRange {
                    lower: macro_f1,
                    upper: macro_f1,
                },
                submission_manifest_sha256: meta.submission_manifest_sha256.to_string(),
                dataset_manifest_sha256: manifest.canonical_sha256(),
                evaluated_at: chrono::Utc::now().to_rfc3339(),
                report_sha256: String::new(),
                immutable_read_only: true,
                note:
                    "ASSIN 2 binary Entailment vs None evaluation (zero synthetic contradictions)."
                        .to_string(),
            }))
        }

        /// Scores frozen ordinal similarity predictions against ASSIN 2 5-level gold similarity (`[1.0, 5.0]`).
        pub fn score_assin2_ordinal_full(
            &self,
            preds: &[OrdinalFinalPrediction],
            scale_min: f64,
            meta: &FinalEvalExecMeta<'_>,
        ) -> Result<FullFinalEvalReport> {
            let dir = self.root.join("assin2");
            let manifest = DatasetManifest::load(&dir.join("manifest.json"))?;
            let truth = read_jsonl::<Assin2Pair>(&dir.join("final_test.jsonl"))?;
            let rows: Vec<(String, f64)> =
                truth.into_iter().map(|t| (t.id, t.similarity)).collect();
            self.score_ordinal_truth_rows(
                "assin2",
                &manifest,
                &rows,
                preds,
                scale_min,
                meta,
                "ASSIN 2 5-level ordinal STS regression evaluation (MAE, RMSE, Spearman, Kendall tau, exact/within-1).",
            )
        }

        /// Scores frozen ordinal rubric predictions against generic `{id, text, gold_score}` partitions.
        pub fn score_ordinal_text_full(
            &self,
            id: &str,
            preds: &[OrdinalFinalPrediction],
            scale_min: f64,
            meta: &FinalEvalExecMeta<'_>,
        ) -> Result<FullFinalEvalReport> {
            let dir = self.root.join(id);
            let manifest = DatasetManifest::load(&dir.join("manifest.json"))?;
            let truth = read_jsonl::<OrdinalTextRawRow>(&dir.join("final_test.jsonl"))?;
            let rows: Vec<(String, f64)> =
                truth.into_iter().map(|t| (t.id, t.gold_score)).collect();
            self.score_ordinal_truth_rows(
                id,
                &manifest,
                &rows,
                preds,
                scale_min,
                meta,
                "Ordinal rubric regression evaluation (MAE, RMSE, Spearman, Kendall tau, exact/within-1).",
            )
        }

        #[allow(clippy::too_many_arguments)]
        fn score_ordinal_truth_rows(
            &self,
            dataset_id: &str,
            manifest: &DatasetManifest,
            truth_rows: &[(String, f64)],
            preds: &[OrdinalFinalPrediction],
            scale_min: f64,
            meta: &FinalEvalExecMeta<'_>,
            note: &str,
        ) -> Result<FullFinalEvalReport> {
            use crate::cognitive::{
                expected_calibration_error, ConfidenceObservation, ConfusionMatrix,
            };
            use crate::noul_predicates::score_ordinal_predictions;

            let by_id: BTreeMap<&str, &OrdinalFinalPrediction> =
                preds.iter().map(|p| (p.id.as_str(), p)).collect();

            let mut pairs = Vec::with_capacity(truth_rows.len());
            let mut golds = Vec::with_capacity(truth_rows.len());
            let mut cm = ConfusionMatrix::default();
            let mut obs = Vec::with_capacity(truth_rows.len());
            let mut rc_inputs = Vec::with_capacity(truth_rows.len());
            let mut flags = Vec::with_capacity(truth_rows.len());
            let mut taxonomy: BTreeMap<String, usize> = BTreeMap::new();
            let mut decided = 0usize;
            let mut abstained = 0usize;
            let mut exact_ok = 0usize;

            for (row_id, g_val) in truth_rows {
                let g_val = *g_val;
                let g_lvl = (g_val - scale_min).round().clamp(0.0, 4.0) as usize;
                let p_opt = by_id.get(row_id.as_str()).copied();
                let is_abs = p_opt.is_none_or(|p| p.abstained);
                if is_abs {
                    abstained += 1;
                    flags.push(false);
                    *taxonomy.entry("abstained".to_string()).or_default() += 1;
                    continue;
                }
                decided += 1;
                let p = p_opt.unwrap();
                let pred_score = scale_min + p.expected_score;
                let pred_lvl = (pred_score - scale_min).round().clamp(0.0, 4.0) as usize;
                cm.add(&format!("level_{g_lvl}"), &format!("level_{pred_lvl}"));
                let ok = pred_lvl == g_lvl;
                flags.push(ok);
                if ok {
                    exact_ok += 1;
                    *taxonomy.entry("exact_bin".to_string()).or_default() += 1;
                } else if (pred_lvl as isize - g_lvl as isize).abs() <= 1 {
                    *taxonomy.entry("within_one_bin".to_string()).or_default() += 1;
                } else {
                    *taxonomy.entry("off_by_2_or_more".to_string()).or_default() += 1;
                }
                let conf = p.top_confidence.clamp(1e-6, 1.0 - 1e-6);
                obs.push(ConfidenceObservation::new(conf, ok));
                rc_inputs.push((conf, ok));
                pairs.push((pred_score, pred_lvl));
                golds.push(g_val);
            }

            let ord = score_ordinal_predictions(&pairs, &golds);
            let (ece, _) = expected_calibration_error(&obs, 10);
            let macro_f1 = cm.macro_f1().unwrap_or(0.0);
            let raw_acc = ratio_f64(exact_ok, truth_rows.len());
            let sel_acc = ratio_f64(exact_ok, decided);
            let coverage = ratio_f64(decided, truth_rows.len());
            let frr = ratio_f64(abstained, truth_rows.len());
            let (p50, p95, p99, mean_us, qps) = summarize_latencies(meta.latencies_us);

            let mut per_class_metrics = BTreeMap::new();
            for lbl in cm.labels() {
                per_class_metrics.insert(
                    lbl.clone(),
                    PerClassMetric {
                        precision: cm.precision(&lbl),
                        recall: cm.recall(&lbl),
                        f1: cm.f1(&lbl),
                        support: cm.support(&lbl),
                    },
                );
            }

            Ok(finalize_report_sha256(FullFinalEvalReport {
                dataset_id: dataset_id.to_string(),
                candidate_id: meta.candidate_id.to_string(),
                population_total: truth_rows.len(),
                in_scope_total: truth_rows.len(),
                in_scope_decided: decided,
                in_scope_correct: exact_ok,
                in_scope_abstained: abstained,
                raw_agreement: raw_acc,
                selective_accuracy: sel_acc,
                coverage,
                macro_f1,
                micro_f1: raw_acc,
                frr: Some(frr),
                auroc: None,
                aupr: None,
                top_label_ece: ece,
                top_label_brier: 0.0,
                top_label_nll: 0.0,
                multiclass_brier_sum: None,
                multiclass_nll: None,
                ood_total: 0,
                ood_false_accepts: 0,
                ood_far: None,
                ood_precision: None,
                ood_recall: None,
                ood_f1: None,
                roc_auc: None,
                affirmative_precision: None,
                affirmative_recall: None,
                per_class_min_acc: cm.balanced_accuracy(),
                per_class_mean_acc: cm.balanced_accuracy(),
                per_class_metrics,
                risk_coverage_curve: sampled_risk_coverage_curve(&rc_inputs, truth_rows.len(), 20),
                failure_taxonomy: taxonomy,
                ordinal_metrics: Some(ord),
                top_confusions: Vec::new(),
                latency_p50_us: p50,
                latency_p95_us: p95,
                latency_p99_us: p99,
                mean_us,
                throughput_qps: qps,
                artifact_disk_bytes: meta.artifact_disk_bytes,
                weight_ram_bytes: meta.weight_ram_bytes,
                encoder_calls: meta.encoder_calls,
                ci95_accuracy: bootstrap_bool_ci(&flags, 505),
                ci95_ece: bootstrap_ece_ci(&obs, 606),
                ci95_macro_f1: BootstrapRange {
                    lower: macro_f1,
                    upper: macro_f1,
                },
                submission_manifest_sha256: meta.submission_manifest_sha256.to_string(),
                dataset_manifest_sha256: manifest.canonical_sha256(),
                evaluated_at: chrono::Utc::now().to_rfc3339(),
                report_sha256: String::new(),
                immutable_read_only: true,
                note: note.to_string(),
            }))
        }

        /// Scores 4-state Noul evidence predictions (`TRUE`, `FALSE`, `UNKNOWN`, `CONFLICTING_EVIDENCE`).
        pub fn score_noul_4state_full(
            &self,
            id: &str,
            preds: &[Noul4StatePrediction],
            meta: &FinalEvalExecMeta<'_>,
        ) -> Result<FullFinalEvalReport> {
            use crate::cognitive::{
                brier_binary, expected_calibration_error, ConfidenceObservation, ConfusionMatrix,
            };
            use crate::jev_playground::NoulDecisionState;

            let dir = self.root.join(id);
            let manifest = DatasetManifest::load(&dir.join("manifest.json"))?;
            let truth = read_jsonl::<Noul4StateRawRow>(&dir.join("final_test.jsonl"))?;
            let by_id: BTreeMap<&str, &Noul4StatePrediction> =
                preds.iter().map(|p| (p.id.as_str(), p)).collect();

            let label_str = |s: NoulDecisionState| -> &'static str {
                match s {
                    NoulDecisionState::True => "TRUE",
                    NoulDecisionState::False => "FALSE",
                    NoulDecisionState::Unknown => "UNKNOWN",
                    NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
                }
            };

            let mut cm = ConfusionMatrix::default();
            let mut obs: Vec<ConfidenceObservation> = Vec::with_capacity(truth.len());
            let mut rc_inputs: Vec<(f64, bool)> = Vec::with_capacity(truth.len());
            let mut brier_vals: Vec<f64> = Vec::with_capacity(truth.len());
            let mut nll_vals: Vec<f64> = Vec::with_capacity(truth.len());
            let mut flags: Vec<bool> = Vec::with_capacity(truth.len());
            let mut taxonomy: BTreeMap<String, usize> = BTreeMap::new();
            let mut pair_errors: BTreeMap<(String, String), usize> = BTreeMap::new();

            let mut decided_boolean = 0usize;
            let mut correct_boolean = 0usize;
            let mut exact_4state = 0usize;
            let mut non_commit = 0usize;
            let mut aff_tp = 0usize;
            let mut aff_fp = 0usize;
            let mut aff_fn = 0usize;

            for item in &truth {
                let p_opt = by_id.get(item.id.as_str()).copied();
                let pred_state = p_opt
                    .map(|p| p.predicted_state)
                    .unwrap_or(NoulDecisionState::Unknown);
                let exp_s = label_str(item.expected_state);
                let pred_s = label_str(pred_state);
                cm.add(exp_s, pred_s);

                let ok = pred_state == item.expected_state;
                flags.push(ok);
                if ok {
                    exact_4state += 1;
                    *taxonomy.entry("correct".to_string()).or_default() += 1;
                } else {
                    *pair_errors
                        .entry((exp_s.to_string(), pred_s.to_string()))
                        .or_default() += 1;
                    let bucket = match (item.expected_state, pred_state) {
                        (NoulDecisionState::ConflictingEvidence, _) => "missed_conflict",
                        (_, NoulDecisionState::ConflictingEvidence) => "spurious_conflict",
                        (NoulDecisionState::Unknown, _) => "false_certainty_on_unknown",
                        (_, NoulDecisionState::Unknown) => "unjustified_unknown",
                        _ => "polarity_inversion",
                    };
                    *taxonomy.entry(bucket.to_string()).or_default() += 1;
                }

                match pred_state {
                    NoulDecisionState::True | NoulDecisionState::False => {
                        decided_boolean += 1;
                        if ok {
                            correct_boolean += 1;
                        }
                    }
                    NoulDecisionState::Unknown | NoulDecisionState::ConflictingEvidence => {
                        non_commit += 1;
                    }
                }
                match (item.expected_state, pred_state) {
                    (NoulDecisionState::True, NoulDecisionState::True) => aff_tp += 1,
                    (_, NoulDecisionState::True) => aff_fp += 1,
                    (NoulDecisionState::True, _) => aff_fn += 1,
                    _ => {}
                }

                let conf = p_opt
                    .map(|p| p.confidence)
                    .unwrap_or(0.5)
                    .clamp(1e-6, 1.0 - 1e-6);
                obs.push(ConfidenceObservation::new(conf, ok));
                rc_inputs.push((conf, ok));
                brier_vals.push(brier_binary(conf, ok));
                nll_vals.push(if ok { -conf.ln() } else { -(1.0 - conf).ln() });
            }

            let raw_acc = ratio_f64(exact_4state, truth.len());
            let sel_acc = ratio_f64(correct_boolean, decided_boolean);
            let coverage = ratio_f64(decided_boolean, truth.len());
            let frr = ratio_f64(non_commit, truth.len());
            let (ece, _) = expected_calibration_error(&obs, 10);
            let macro_f1 = cm.macro_f1().unwrap_or(0.0);
            let (p50, p95, p99, mean_us, qps) = summarize_latencies(meta.latencies_us);

            let mut per_class_metrics = BTreeMap::new();
            for lbl in cm.labels() {
                per_class_metrics.insert(
                    lbl.clone(),
                    PerClassMetric {
                        precision: cm.precision(&lbl),
                        recall: cm.recall(&lbl),
                        f1: cm.f1(&lbl),
                        support: cm.support(&lbl),
                    },
                );
            }
            let mut top_confusions: Vec<ConfusionPairSummary> = pair_errors
                .into_iter()
                .map(|((expected, predicted), count)| ConfusionPairSummary {
                    expected,
                    predicted,
                    count,
                })
                .collect();
            top_confusions.sort_by_key(|a| std::cmp::Reverse(a.count));
            top_confusions.truncate(10);

            let aff_prec = (aff_tp + aff_fp > 0).then(|| ratio_f64(aff_tp, aff_tp + aff_fp));
            let aff_rec = (aff_tp + aff_fn > 0).then(|| ratio_f64(aff_tp, aff_tp + aff_fn));

            Ok(finalize_report_sha256(FullFinalEvalReport {
                dataset_id: id.to_string(),
                candidate_id: meta.candidate_id.to_string(),
                population_total: truth.len(),
                in_scope_total: truth.len(),
                in_scope_decided: decided_boolean,
                in_scope_correct: exact_4state,
                in_scope_abstained: non_commit,
                raw_agreement: raw_acc,
                selective_accuracy: sel_acc,
                coverage,
                macro_f1,
                micro_f1: raw_acc,
                frr: Some(frr),
                auroc: None,
                aupr: None,
                top_label_ece: ece,
                top_label_brier: mean_f64(&brier_vals),
                top_label_nll: mean_f64(&nll_vals),
                multiclass_brier_sum: None,
                multiclass_nll: None,
                ood_total: 0,
                ood_false_accepts: 0,
                ood_far: None,
                ood_precision: None,
                ood_recall: None,
                ood_f1: None,
                roc_auc: None,
                affirmative_precision: aff_prec,
                affirmative_recall: aff_rec,
                per_class_min_acc: cm.balanced_accuracy(),
                per_class_mean_acc: cm.balanced_accuracy(),
                per_class_metrics,
                risk_coverage_curve: sampled_risk_coverage_curve(&rc_inputs, truth.len(), 20),
                failure_taxonomy: taxonomy,
                ordinal_metrics: None,
                top_confusions,
                latency_p50_us: p50,
                latency_p95_us: p95,
                latency_p99_us: p99,
                mean_us,
                throughput_qps: qps,
                artifact_disk_bytes: meta.artifact_disk_bytes,
                weight_ram_bytes: meta.weight_ram_bytes,
                encoder_calls: meta.encoder_calls,
                ci95_accuracy: bootstrap_bool_ci(&flags, 505),
                ci95_ece: bootstrap_ece_ci(&obs, 606),
                ci95_macro_f1: BootstrapRange {
                    lower: macro_f1,
                    upper: macro_f1,
                },
                submission_manifest_sha256: meta.submission_manifest_sha256.to_string(),
                dataset_manifest_sha256: manifest.canonical_sha256(),
                evaluated_at: chrono::Utc::now().to_rfc3339(),
                report_sha256: String::new(),
                immutable_read_only: true,
                note: "Dynamic 4-state Noul evidence evaluation (TRUE, FALSE, UNKNOWN, CONFLICTING_EVIDENCE)."
                    .to_string(),
            }))
        }
    }

    fn ratio_f64(num: usize, den: usize) -> f64 {
        if den == 0 {
            0.0
        } else {
            num as f64 / den as f64
        }
    }

    fn mean_f64(vals: &[f64]) -> f64 {
        if vals.is_empty() {
            0.0
        } else {
            vals.iter().sum::<f64>() / vals.len() as f64
        }
    }

    fn summarize_latencies(samples: &[u128]) -> (u128, u128, u128, f64, f64) {
        if samples.is_empty() {
            return (0, 0, 0, 0.0, 0.0);
        }
        let mut s = samples.to_vec();
        s.sort_unstable();
        let sum: u128 = s.iter().sum();
        let mean_us = sum as f64 / s.len() as f64;
        let qps = if sum == 0 {
            0.0
        } else {
            s.len() as f64 / (sum as f64 / 1_000_000.0)
        };
        let p = |pct: usize| s[((s.len() - 1) * pct) / 100];
        (p(50), p(95), p(99), mean_us, qps)
    }

    fn roc_auc_pairs(pairs: &[(f64, bool)]) -> f64 {
        let mut pos_s = Vec::new();
        let mut neg_s = Vec::new();
        for &(s, y) in pairs {
            if y {
                pos_s.push(s);
            } else {
                neg_s.push(s);
            }
        }
        if pos_s.is_empty() || neg_s.is_empty() {
            return 0.5;
        }
        let mut wins = 0.0;
        for &p in &pos_s {
            for &n in &neg_s {
                if p > n {
                    wins += 1.0;
                } else if (p - n).abs() < 1e-12 {
                    wins += 0.5;
                }
            }
        }
        wins / (pos_s.len() * neg_s.len()) as f64
    }

    fn pr_auc_pairs(pairs: &[(f64, bool)]) -> f64 {
        let mut sorted = pairs.to_vec();
        sorted.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let pos_total = sorted.iter().filter(|x| x.1).count();
        if pos_total == 0 || sorted.is_empty() {
            return 0.0;
        }
        let mut tp = 0usize;
        let mut prev_rec = 0.0;
        let mut aupr = 0.0;
        for (idx, &(_, is_pos)) in sorted.iter().enumerate() {
            if is_pos {
                tp += 1;
                let rec = tp as f64 / pos_total as f64;
                let prec = tp as f64 / (idx + 1) as f64;
                aupr += prec * (rec - prev_rec);
                prev_rec = rec;
            }
        }
        aupr
    }

    fn sampled_risk_coverage_curve(
        inputs: &[(f64, bool)],
        total_population: usize,
        max_points: usize,
    ) -> Vec<sealed_final_eval::RiskCoveragePoint> {
        if inputs.is_empty() || total_population == 0 {
            return Vec::new();
        }
        let mut sorted = inputs.to_vec();
        sorted.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let n = sorted.len();
        let step = (n / max_points.max(1)).max(1);
        let mut correct_so_far = 0usize;
        let mut out = Vec::new();
        for (idx, &(thr, ok)) in sorted.iter().enumerate() {
            if ok {
                correct_so_far += 1;
            }
            let decided = idx + 1;
            if decided % step == 0 || decided == n {
                let sel_acc = correct_so_far as f64 / decided as f64;
                out.push(sealed_final_eval::RiskCoveragePoint {
                    threshold: thr,
                    decided,
                    coverage: decided as f64 / total_population as f64,
                    selective_accuracy: sel_acc,
                    risk: 1.0 - sel_acc,
                });
            }
        }
        out
    }

    fn finalize_report_sha256(
        mut report: sealed_final_eval::FullFinalEvalReport,
    ) -> sealed_final_eval::FullFinalEvalReport {
        report.report_sha256.clear();
        let bytes = serde_json::to_vec(&report).unwrap_or_default();
        report.report_sha256 = sha256_hex(&bytes);
        report
    }

    fn splitmix_next(state: &mut u64) -> u64 {
        *state = state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    fn bootstrap_bool_ci(vals: &[bool], seed: u64) -> BootstrapRange {
        if vals.is_empty() {
            return BootstrapRange {
                lower: 0.0,
                upper: 0.0,
            };
        }
        let mut rng = seed;
        let n = vals.len();
        let mut means = Vec::with_capacity(400);
        for _ in 0..400 {
            let mut hits = 0usize;
            for _ in 0..n {
                let idx = (splitmix_next(&mut rng) as usize) % n;
                if vals[idx] {
                    hits += 1;
                }
            }
            means.push(hits as f64 / n as f64);
        }
        means.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        BootstrapRange {
            lower: means[10],
            upper: means[389],
        }
    }

    fn bootstrap_ece_ci(
        obs: &[crate::cognitive::ConfidenceObservation],
        seed: u64,
    ) -> BootstrapRange {
        if obs.is_empty() {
            return BootstrapRange {
                lower: 0.0,
                upper: 0.0,
            };
        }
        let mut rng = seed;
        let n = obs.len();
        let mut eces = Vec::with_capacity(400);
        let mut buf = Vec::with_capacity(n);
        for _ in 0..400 {
            buf.clear();
            for _ in 0..n {
                let idx = (splitmix_next(&mut rng) as usize) % n;
                buf.push(obs[idx]);
            }
            let (ece, _) = crate::cognitive::expected_calibration_error(&buf, 10);
            eces.push(ece);
        }
        eces.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        BootstrapRange {
            lower: eces[10],
            upper: eces[389],
        }
    }

    pub(crate) fn write_final_export<T: Serialize>(
        root: &Path,
        id: &str,
        manifest: &DatasetManifest,
        rows: &[T],
    ) -> Result<()> {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir)?;
        write_jsonl_atomic(&dir.join("final_test.jsonl"), rows)?;
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(manifest)?,
        )?;
        Ok(())
    }
}

fn assert_no_final_leak_in_dev_dir(dir: &Path) -> Result<()> {
    for forbidden in ["final_test.jsonl", "test.jsonl", "test.csv", "test.xml"] {
        if dir.join(forbidden).exists() {
            bail!(
                "evaluation isolation violation: `{}` found inside development export {}",
                forbidden,
                dir.display()
            );
        }
    }
    Ok(())
}

fn write_dev_export_intent(
    dir: &Path,
    manifest: &DatasetManifest,
    train: &[IntentExample],
    calibration: &[IntentExample],
    validation: &[IntentExample],
) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    write_jsonl_atomic(&dir.join("train.jsonl"), train)?;
    write_jsonl_atomic(&dir.join("calibration.jsonl"), calibration)?;
    write_jsonl_atomic(&dir.join("validation.jsonl"), validation)?;
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(manifest)?,
    )?;
    assert_no_final_leak_in_dev_dir(dir)?;
    Ok(())
}

fn write_dev_export_assin2(
    dir: &Path,
    manifest: &DatasetManifest,
    train: &[Assin2Pair],
    calibration: &[Assin2Pair],
    validation: &[Assin2Pair],
) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    write_jsonl_atomic(&dir.join("train.jsonl"), train)?;
    write_jsonl_atomic(&dir.join("calibration.jsonl"), calibration)?;
    write_jsonl_atomic(&dir.join("validation.jsonl"), validation)?;
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(manifest)?,
    )?;
    assert_no_final_leak_in_dev_dir(dir)?;
    Ok(())
}

fn write_jsonl_atomic<T: Serialize>(path: &Path, rows: &[T]) -> Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("jsonl.part");
    {
        let mut f = std::fs::File::create(&tmp)?;
        for row in rows {
            let line = serde_json::to_string(row)?;
            writeln!(f, "{line}")?;
        }
        f.flush()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn read_jsonl<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Vec<T>> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let item: T = serde_json::from_str(trimmed)
            .with_context(|| format!("invalid JSONL in {} line {}", path.display(), idx + 1))?;
        out.push(item);
    }
    Ok(out)
}

fn compute_split_digest(dir: &Path) -> Result<String> {
    let mut hasher = Sha256::new();
    for file in ["train.jsonl", "calibration.jsonl", "validation.jsonl"] {
        let bytes = std::fs::read(dir.join(file))?;
        hasher.update(file.as_bytes());
        hasher.update(b":");
        hasher.update(&bytes);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn stratified_split_3way(
    items: &[IntentExample],
    train_pct: usize,
    cal_pct: usize,
    salt: &str,
) -> (Vec<IntentExample>, Vec<IntentExample>, Vec<IntentExample>) {
    let mut by_label: BTreeMap<String, Vec<IntentExample>> = BTreeMap::new();
    for item in items {
        by_label
            .entry(item.label.clone())
            .or_default()
            .push(item.clone());
    }
    let mut train = Vec::new();
    let mut cal = Vec::new();
    let mut val = Vec::new();
    for (_label, mut group) in by_label {
        group.sort_by(|a, b| {
            let ha = sha256_salted(salt, &a.text);
            let hb = sha256_salted(salt, &b.text);
            ha.cmp(&hb).then_with(|| a.id.cmp(&b.id))
        });
        let n = group.len();
        let n_train = ((n * train_pct) / 100).max(1);
        let n_cal = ((n * cal_pct) / 100).max(1).min(n.saturating_sub(n_train));
        for (idx, item) in group.into_iter().enumerate() {
            if idx < n_train {
                train.push(item);
            } else if idx < n_train + n_cal {
                cal.push(item);
            } else {
                val.push(item);
            }
        }
    }
    (train, cal, val)
}

fn stratified_split_2way(
    items: &[IntentExample],
    first_pct: usize,
    salt: &str,
) -> (Vec<IntentExample>, Vec<IntentExample>) {
    let mut by_label: BTreeMap<String, Vec<IntentExample>> = BTreeMap::new();
    for item in items {
        by_label
            .entry(item.label.clone())
            .or_default()
            .push(item.clone());
    }
    let mut first = Vec::new();
    let mut second = Vec::new();
    for (_label, mut group) in by_label {
        group.sort_by(|a, b| {
            let ha = sha256_salted(salt, &a.text);
            let hb = sha256_salted(salt, &b.text);
            ha.cmp(&hb).then_with(|| a.id.cmp(&b.id))
        });
        let n = group.len();
        let cutoff = ((n * first_pct) / 100).max(1).min(n);
        for (idx, item) in group.into_iter().enumerate() {
            if idx < cutoff {
                first.push(item);
            } else {
                second.push(item);
            }
        }
    }
    (first, second)
}

fn stratified_split_2way_assin(
    items: &[Assin2Pair],
    first_per_mille: usize,
    salt: &str,
) -> (Vec<Assin2Pair>, Vec<Assin2Pair>) {
    let mut by_label: BTreeMap<&str, Vec<Assin2Pair>> = BTreeMap::new();
    for item in items {
        by_label
            .entry(item.entailment.as_str())
            .or_default()
            .push(item.clone());
    }
    let mut first = Vec::new();
    let mut second = Vec::new();
    for (_label, mut group) in by_label {
        group.sort_by(|a, b| {
            let ha = sha256_salted(salt, &format!("{}\0{}", a.premise, a.hypothesis));
            let hb = sha256_salted(salt, &format!("{}\0{}", b.premise, b.hypothesis));
            ha.cmp(&hb).then_with(|| a.id.cmp(&b.id))
        });
        let n = group.len();
        let cutoff = ((n * first_per_mille) / 1000).max(1).min(n);
        for (idx, item) in group.into_iter().enumerate() {
            if idx < cutoff {
                first.push(item);
            } else {
                second.push(item);
            }
        }
    }
    (first, second)
}

fn parse_banking_csv(
    csv_text: &str,
    prefix: &str,
    allowed: &BTreeSet<String>,
) -> Result<Vec<IntentExample>> {
    let rows = parse_two_col_csv_records(csv_text)?;
    if rows.is_empty() {
        bail!("empty banking77 csv");
    }
    let (h0, h1) = &rows[0];
    if !h0.trim().eq_ignore_ascii_case("text") || !h1.trim().eq_ignore_ascii_case("category") {
        bail!("unexpected banking77 header: {h0},{h1}");
    }
    let mut out = Vec::with_capacity(rows.len().saturating_sub(1));
    for (idx, (text, raw_cat)) in rows.into_iter().skip(1).enumerate() {
        let category = raw_cat.trim().to_string();
        if !allowed.contains(&category) {
            bail!("unknown banking77 category `{category}` at row {}", idx + 2);
        }
        out.push(IntentExample {
            id: format!("{prefix}_{idx:05}"),
            text,
            label: category,
            domain: Some("banking".to_string()),
            is_oos: false,
        });
    }
    Ok(out)
}

fn parse_two_col_csv_records(csv_text: &str) -> Result<Vec<(String, String)>> {
    let mut records = Vec::new();
    let mut cols: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = csv_text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => {
                cols.push(std::mem::take(&mut cur));
            }
            '\r' | '\n' if !in_quotes => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                cols.push(std::mem::take(&mut cur));
                if !(cols.len() == 1 && cols[0].trim().is_empty()) {
                    if cols.len() != 2 {
                        bail!("expected 2 CSV columns, found {}", cols.len());
                    }
                    let c1 = cols.pop().unwrap();
                    let c0 = cols.pop().unwrap();
                    records.push((c0, c1));
                }
                cols.clear();
            }
            other => cur.push(other),
        }
    }
    if in_quotes {
        bail!("unterminated quoted CSV field");
    }
    if !cur.is_empty() || !cols.is_empty() {
        cols.push(cur);
        if cols.len() != 2 {
            bail!("expected 2 CSV columns, found {}", cols.len());
        }
        let c1 = cols.pop().unwrap();
        let c0 = cols.pop().unwrap();
        records.push((c0, c1));
    }
    Ok(records)
}

fn parse_assin2_xml(xml: &str, prefix: &str) -> Result<Vec<Assin2Pair>> {
    let mut pairs = Vec::new();
    let mut cursor = xml;
    let mut seq = 0usize;
    while let Some(start) = cursor.find("<pair ") {
        let rest = &cursor[start..];
        let Some(tag_end) = rest.find('>') else {
            bail!("unterminated <pair> start tag");
        };
        let attrs = &rest[..tag_end];
        let Some(close_idx) = rest.find("</pair>") else {
            bail!("unterminated </pair> tag");
        };
        let body = &rest[tag_end + 1..close_idx];

        let id = xml_attr(attrs, "id").unwrap_or_else(|| format!("{prefix}_{seq:05}"));
        let entail_raw = xml_attr(attrs, "entailment")
            .ok_or_else(|| anyhow::anyhow!("missing entailment attr in ASSIN2 pair {id}"))?;
        let sim_raw = xml_attr(attrs, "similarity")
            .ok_or_else(|| anyhow::anyhow!("missing similarity attr in ASSIN2 pair {id}"))?;
        let entailment = Assin2Entailment::parse(&entail_raw)?;
        let similarity: f64 = sim_raw
            .trim()
            .parse()
            .with_context(|| format!("invalid similarity `{sim_raw}` in ASSIN2 pair {id}"))?;
        let premise = xml_tag_text(body, "t")
            .ok_or_else(|| anyhow::anyhow!("missing <t> tag in ASSIN2 pair {id}"))?;
        let hypothesis = xml_tag_text(body, "h")
            .ok_or_else(|| anyhow::anyhow!("missing <h> tag in ASSIN2 pair {id}"))?;

        pairs.push(Assin2Pair {
            id: format!("{prefix}_{id}"),
            premise: unescape_xml(&premise),
            hypothesis: unescape_xml(&hypothesis),
            entailment,
            similarity,
        });
        seq += 1;
        cursor = &rest[close_idx + "</pair>".len()..];
    }
    if pairs.is_empty() {
        bail!("parsed zero pairs from ASSIN2 XML");
    }
    Ok(pairs)
}

fn xml_attr(attrs: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=\"");
    let start = attrs.find(&needle)? + needle.len();
    let end = attrs[start..].find('"')?;
    Some(attrs[start..start + end].to_string())
}

fn xml_tag_text(body: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = body.find(&open)? + open.len();
    let end = body[start..].find(&close)?;
    Some(body[start..start + end].trim().to_string())
}

fn unescape_xml(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

pub fn sha256_seeded(seed: u64, text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(seed.to_string().as_bytes());
    hasher.update(b"\0");
    hasher.update(text.as_bytes());
    hex::encode(hasher.finalize())
}

fn sha256_salted(salt: &str, text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(b"\0");
    hasher.update(text.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn sha256_file(path: &Path) -> Result<(String, u64)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((hex::encode(hasher.finalize()), total))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("alr-extds-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn csv_and_assin2_parsers_handle_quotes_and_labels() {
        let csv =
            "text,category\n\"Hello,\n\"\"card\"\"?\",card_arrival\nSimple query,pin_blocked\n";
        let mut allowed = BTreeSet::new();
        allowed.insert("card_arrival".to_string());
        allowed.insert("pin_blocked".to_string());
        let rows = parse_banking_csv(csv, "t", &allowed).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].text, "Hello,\n\"card\"?");
        assert_eq!(rows[1].label, "pin_blocked");

        let xml = r#"<entailment-corpus>
            <pair entailment="Entailment" id="1" similarity="4.8"><t>A &amp; B</t><h>A</h></pair>
            <pair entailment="None" id="2" similarity="1.5"><t>C</t><h>D</h></pair>
        </entailment-corpus>"#;
        let pairs = parse_assin2_xml(xml, "ax").unwrap();
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0].entailment, Assin2Entailment::Entailment);
        assert_eq!(pairs[0].premise, "A & B");
        assert_eq!(pairs[1].entailment, Assin2Entailment::None);
    }

    #[test]
    fn dev_bundle_rejects_leaked_final_file_and_samples_deterministically() {
        let root = temp_root("isolation");
        let dev_root = root.join("datasets");
        let final_root = root.join("final");
        let manifests = dev_root.join("manifests");
        let export_dir = dev_root.join("dev_export").join("toy");
        std::fs::create_dir_all(&manifests).unwrap();
        std::fs::create_dir_all(&export_dir).unwrap();

        let manifest = DatasetManifest {
            schema: 1,
            dataset_id: "toy".into(),
            original_author: "test".into(),
            source_url: "https://example.invalid".into(),
            revision: "0123456789abcdef0123456789abcdef01234567".into(),
            license: "CC-BY-4.0".into(),
            attribution: "test".into(),
            language: "en".into(),
            task: "intent".into(),
            files: vec![DatasetFileSpec {
                path: "train.csv".into(),
                url: "https://example.invalid/train.csv".into(),
                sha256: "a".repeat(64),
                bytes: 10,
            }],
            partitions: vec!["train".into(), "calibration".into(), "validation".into()],
            sample_counts: BTreeMap::new(),
            label_mapping: BTreeMap::new(),
            provenance: "test".into(),
            known_contamination_risks: vec![],
        };
        std::fs::write(
            export_dir.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        let train = vec![
            IntentExample {
                id: "1".into(),
                text: "a1".into(),
                label: "a".into(),
                domain: None,
                is_oos: false,
            },
            IntentExample {
                id: "2".into(),
                text: "a2".into(),
                label: "a".into(),
                domain: None,
                is_oos: false,
            },
            IntentExample {
                id: "3".into(),
                text: "b1".into(),
                label: "b".into(),
                domain: None,
                is_oos: false,
            },
            IntentExample {
                id: "4".into(),
                text: "b2".into(),
                label: "b".into(),
                domain: None,
                is_oos: false,
            },
        ];
        write_jsonl_atomic(&export_dir.join("train.jsonl"), &train).unwrap();
        write_jsonl_atomic::<IntentExample>(&export_dir.join("calibration.jsonl"), &[]).unwrap();
        write_jsonl_atomic::<IntentExample>(&export_dir.join("validation.jsonl"), &[]).unwrap();

        let store = DatasetStore::new(&dev_root, &final_root);
        let bundle = store.load_dev_intent_bundle("toy").unwrap();
        let (s1, eff1) = bundle.sample_balanced_train(11, 1);
        let (s2, eff2) = bundle.sample_balanced_train(11, 2);
        assert_eq!(eff1, 1);
        assert_eq!(eff2, 2);
        assert_eq!(s1.len(), 2);
        // Nested prefix property: 1-shot sample is a prefix of 2-shot per class.
        for ex in &s1 {
            assert!(s2.iter().any(|x| x.id == ex.id));
        }

        // Leaking final_test.jsonl into dev_export must fail load_dev_intent_bundle.
        std::fs::write(export_dir.join("final_test.jsonl"), b"{}\n").unwrap();
        assert!(store.load_dev_intent_bundle("toy").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn final_eval_handle_refuses_dev_export_path() {
        assert!(
            sealed_final_eval::FinalEvalHandle::open("data/datasets/dev_export/banking77").is_err()
        );
    }
}
