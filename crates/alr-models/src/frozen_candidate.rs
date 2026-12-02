//! Frozen candidate artifacts, integrity manifests, and read-only final evaluator (V5–V8.9).
//!
//! Strictly separates development artifact creation from isolated final test scoring:
//! * Development code writes serialized artifacts, calibrators, thresholds, and raw
//!   validation predictions into frozen directories (`models/frozen/...`).
//! * Final evaluation (`evaluate_submission_manifest` / `evaluate_submission_manifest_v2`)
//!   verifies every SHA-256 digest before executing in read-only mode against
//!   `sealed_final_eval::FinalEvalHandle`, never modifying input files, and reporting
//!   explicit `Unsupported` status for non-executable or unimplemented artifact formats.

use crate::calibration::Calibrator;
use crate::classifiers::{ClassifierPrediction, DenseLinearClassifier, SparseLinearClassifier};
use crate::compact_verifier::CompactVerifier;
use crate::compiled_store::{CompiledDomainIndex, RetrievalMode};
use crate::compression::{CompressedSparseClassifier, IndexedSharedSkillBank};
use crate::compression_v2::CompressedSparseV2;
use crate::decision_runtime::RiskClass;
use crate::dynamic_choice::{self, Candidate as DynamicCandidate, DynamicChoiceOptions};
use crate::dynamic_score::{self, Rubric};
use crate::external_datasets::sealed_final_eval::{
    Assin2FinalPrediction, FinalEvalExecMeta, FinalEvalHandle, FinalEvalLedgerEntry,
    FullFinalEvalReport, IntentFinalPrediction, Noul4StatePrediction, OrdinalFinalPrediction,
    UnlabeledEvalItem,
};
use crate::external_datasets::{sha256_file, sha256_hex, Assin2Entailment};
use crate::jev_playground::NoulDecisionState;
use crate::knowledge::CompiledSkill;
use crate::knowledge_artifact::{ArtifactDecision, Capability, KnowledgeArtifact};
use crate::noul_evidence;
use crate::noul_predicates::{
    evaluate_predicate, format_assin2_ordinal_pair, OrdinalScorePredictor, PredicateDecision,
    PredicateExpr,
};
use crate::noul_router::NoulBinaryDomainClassifier;
use crate::open_world::{
    accept_layered, extract_open_world_signals, LayeredGateConfig, PerIntentOvrBank,
    SparseClassCentroids,
};
use crate::semantic_compiler::{SemanticCompilerModel, SEMANTIC_REPR_MAGIC};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const SUBMISSION_MANIFEST_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FrozenModelArtifact {
    SparseLinear {
        dataset_id: String,
        feature_label: String,
        oos_threshold: Option<f64>,
        classifier: SparseLinearClassifier,
    },
    DenseE5Linear {
        dataset_id: String,
        model_id: String,
        model_manifest_sha256: String,
        oos_threshold: Option<f64>,
        classifier: DenseLinearClassifier,
    },
    NoulBinarySparse {
        dataset_id: String,
        cutoff: f64,
        classifier: NoulBinaryDomainClassifier,
    },
    CompressedSparse {
        dataset_id: String,
        precision: String,
        oos_threshold: Option<f64>,
        classifier: CompressedSparseClassifier,
    },
    CompressedBinaryRef {
        dataset_id: String,
        precision: String,
        binary_path: String,
        binary_sha256: String,
        oos_threshold: Option<f64>,
        ram_bytes: usize,
    },
    OpenWorldLayeredSparse {
        dataset_id: String,
        classifier: SparseLinearClassifier,
        centroids: SparseClassCentroids,
        ovr_bank: Option<PerIntentOvrBank>,
        gate: LayeredGateConfig,
        #[serde(default)]
        revoked_intents: BTreeSet<String>,
        #[serde(default)]
        known_intents: Option<BTreeSet<String>>,
    },
    IndexedSkillBank {
        dataset_id: String,
        bank: IndexedSharedSkillBank,
        #[serde(default)]
        known_intents: Option<BTreeSet<String>>,
    },
    OrdinalScore {
        dataset_id: String,
        scale_min: f64,
        scale_max: f64,
        predictor: OrdinalScorePredictor,
    },
    CompressedSparseV2Ref {
        dataset_id: String,
        binary_path: String,
        binary_sha256: String,
        oos_threshold: Option<f64>,
    },
    KnowledgeArtifactRef {
        dataset_id: String,
        artifact_path: String,
        artifact_sha256: String,
        #[serde(default)]
        verifier_path: Option<String>,
        #[serde(default)]
        verifier_sha256: Option<String>,
        #[serde(default)]
        known_intents: Option<BTreeSet<String>>,
        #[serde(default)]
        prefer_base_only: bool,
    },
    CompiledDomainIndexSpec {
        dataset_id: String,
        domain: String,
        skills_path: String,
        skills_sha256: String,
        min_margin: f64,
        #[serde(default)]
        known_intents: Option<BTreeSet<String>>,
    },
    DynamicChoiceSpec {
        dataset_id: String,
        #[serde(default)]
        default_candidates: Vec<DynamicCandidate>,
        #[serde(default)]
        verifier_path: Option<String>,
        #[serde(default)]
        verifier_sha256: Option<String>,
        #[serde(default)]
        options: DynamicChoiceOptions,
    },
    /// V9.0 compact learned semantic representation (`ALRSR1` or `ALRKA1` with
    /// `SemanticRepresentation`) for candidate-conditioned dynamic `Choice`.
    SemanticChoiceSpec {
        dataset_id: String,
        #[serde(default)]
        default_candidates: Vec<DynamicCandidate>,
        representation_path: String,
        representation_sha256: String,
        #[serde(default)]
        verifier_path: Option<String>,
        #[serde(default)]
        verifier_sha256: Option<String>,
        #[serde(default)]
        options: DynamicChoiceOptions,
    },
    DynamicScoreSpec {
        dataset_id: String,
        rubric: Rubric,
    },
    /// V9.4 shared-encoder ordinal `Score` representation (`ALRSR1` with `spec.v94`)
    /// evaluating previously unseen rubrics and ASSIN2 STS without ONNX runtime deps.
    SemanticScoreSpec {
        dataset_id: String,
        rubric: Rubric,
        representation_path: String,
        representation_sha256: String,
    },
    NoulFourStateEvidence {
        dataset_id: String,
    },
    /// V9.3 task-conditioned semantic reasoning representation (`ALRSR1` or `ALRKA1`)
    /// for canonical 4-state `Noul` proposition evaluation.
    SemanticNoulSpec {
        dataset_id: String,
        representation_path: String,
        representation_sha256: String,
    },
    PredicateExprSpec {
        dataset_id: String,
        expr: PredicateExpr,
    },
    CascadeRuntimeBundle {
        dataset_id: String,
        #[serde(default)]
        skills_path: Option<String>,
        #[serde(default)]
        skills_sha256: Option<String>,
        #[serde(default)]
        min_margin: Option<f64>,
        artifact_path: String,
        artifact_sha256: String,
        #[serde(default)]
        verifier_path: Option<String>,
        #[serde(default)]
        verifier_sha256: Option<String>,
        #[serde(default)]
        known_intents: Option<BTreeSet<String>>,
    },
    UnsupportedArtifact {
        dataset_id: String,
        artifact_kind: String,
        reason: String,
    },
}

impl FrozenModelArtifact {
    pub fn weight_ram_bytes(&self) -> usize {
        match self {
            Self::SparseLinear { classifier, .. } => classifier.weight_bytes(),
            Self::DenseE5Linear { classifier, .. } => classifier.weight_bytes(),
            Self::NoulBinarySparse { classifier, .. } => classifier.classifier.weight_bytes(),
            Self::CompressedSparse { classifier, .. } => classifier.total_ram_bytes(),
            Self::CompressedBinaryRef { ram_bytes, .. } => *ram_bytes,
            Self::OpenWorldLayeredSparse { classifier, .. } => classifier.weight_bytes(),
            Self::IndexedSkillBank { bank, .. } => bank.total_ram_bytes(),
            Self::OrdinalScore { predictor, .. } => predictor
                .cumulative_heads
                .iter()
                .map(|c| c.weight_bytes())
                .sum(),
            Self::CompressedSparseV2Ref { .. }
            | Self::KnowledgeArtifactRef { .. }
            | Self::CompiledDomainIndexSpec { .. }
            | Self::DynamicChoiceSpec { .. }
            | Self::SemanticChoiceSpec { .. }
            | Self::DynamicScoreSpec { .. }
            | Self::SemanticScoreSpec { .. }
            | Self::NoulFourStateEvidence { .. }
            | Self::SemanticNoulSpec { .. }
            | Self::PredicateExprSpec { .. }
            | Self::CascadeRuntimeBundle { .. }
            | Self::UnsupportedArtifact { .. } => 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrozenCalibratorArtifact {
    pub schema: u32,
    pub candidate_id: String,
    pub dataset_id: String,
    pub fitted_on_split: String,
    pub selection_basis: String,
    pub calibrator: Calibrator,
    pub cal_samples: usize,
    pub cal_nll: f64,
    pub cal_ece: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationPredictionRecord {
    pub id: String,
    pub truth: String,
    pub predicted: String,
    pub raw_prob: f64,
    pub calibrated_prob: f64,
    pub abstained: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrozenCandidateSpec {
    pub candidate_id: String,
    pub dataset_id: String,
    pub status: String,
    pub artifact_kind: String,
    pub artifact_path: String,
    pub artifact_sha256: String,
    pub artifact_bytes: u64,
    pub weight_ram_bytes: usize,
    pub teacher_artifact_path: Option<String>,
    pub teacher_artifact_sha256: Option<String>,
    pub calibrator_path: String,
    pub calibrator_sha256: String,
    pub calibrator_method: String,
    pub thresholds: serde_json::Value,
    pub training_config: serde_json::Value,
    pub feature_config: serde_json::Value,
    pub model_revision: String,
    pub dataset_manifest_sha256: String,
    pub dev_split_sha256: String,
    pub val_predictions_path: Option<String>,
    pub val_predictions_sha256: Option<String>,
    pub validation_metrics: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrozenSubmissionManifest {
    pub schema: u32,
    pub round: String,
    pub git_revision: String,
    pub snapshot_id: String,
    pub toolchain: String,
    pub hardware: serde_json::Value,
    pub created_at: String,
    pub reconstruction_note: String,
    pub maintainer_eval_command: String,
    pub candidates: Vec<FrozenCandidateSpec>,
    #[serde(default)]
    pub manifest_sha256: String,
}

impl FrozenSubmissionManifest {
    pub fn compute_manifest_sha256(&self) -> String {
        let mut copy = self.clone();
        copy.manifest_sha256 = String::new();
        let bytes = serde_json::to_vec(&copy).unwrap_or_default();
        sha256_hex(&bytes)
    }

    pub fn finalize_hash(&mut self) {
        self.manifest_sha256.clear();
        if let Ok(bytes) = serde_json::to_vec(self) {
            if let Ok(normalized) = serde_json::from_slice::<Self>(&bytes) {
                *self = normalized;
            }
        }
        self.manifest_sha256 = self.compute_manifest_sha256();
    }

    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read submission manifest {}", path.display()))?;
        let manifest: Self = serde_json::from_str(&raw)?;
        if manifest.schema != SUBMISSION_MANIFEST_SCHEMA {
            bail!(
                "unsupported submission manifest schema {} (expected {})",
                manifest.schema,
                SUBMISSION_MANIFEST_SCHEMA
            );
        }
        let expected = manifest.compute_manifest_sha256();
        if manifest.manifest_sha256 != expected {
            bail!(
                "submission manifest integrity check failed: expected `{expected}`, found `{}`",
                manifest.manifest_sha256
            );
        }
        Ok(manifest)
    }

    /// Verify every referenced artifact, optional teacher, and calibrator SHA-256 on disk.
    pub fn verify_files(&self, base_dir: &Path) -> Result<()> {
        for cand in &self.candidates {
            verify_safe_rel_path(&cand.artifact_path)?;
            verify_safe_rel_path(&cand.calibrator_path)?;
            let art_path = base_dir.join(&cand.artifact_path);
            let (digest, bytes) = sha256_file(&art_path).with_context(|| {
                format!(
                    "missing frozen artifact `{}` for `{}`",
                    art_path.display(),
                    cand.candidate_id
                )
            })?;
            if digest != cand.artifact_sha256 || bytes != cand.artifact_bytes {
                bail!(
                    "frozen artifact hash/size mismatch for `{}`: expected ({}, {} B), got ({}, {} B)",
                    cand.candidate_id,
                    cand.artifact_sha256,
                    cand.artifact_bytes,
                    digest,
                    bytes
                );
            }
            let art_bytes = std::fs::read(&art_path)?;
            if let Ok(parsed_art) = serde_json::from_slice::<FrozenModelArtifact>(&art_bytes) {
                match parsed_art {
                    FrozenModelArtifact::CompressedBinaryRef {
                        binary_path,
                        binary_sha256,
                        ..
                    }
                    | FrozenModelArtifact::CompressedSparseV2Ref {
                        binary_path,
                        binary_sha256,
                        ..
                    } => {
                        verify_safe_rel_and_digest(
                            base_dir,
                            &binary_path,
                            &binary_sha256,
                            &cand.candidate_id,
                            "compressed binary",
                        )?;
                    }
                    FrozenModelArtifact::KnowledgeArtifactRef {
                        artifact_path,
                        artifact_sha256,
                        verifier_path,
                        verifier_sha256,
                        ..
                    } => {
                        verify_safe_rel_and_digest(
                            base_dir,
                            &artifact_path,
                            &artifact_sha256,
                            &cand.candidate_id,
                            "ALRKA1 artifact",
                        )?;
                        if let (Some(vp), Some(vsha)) = (&verifier_path, &verifier_sha256) {
                            verify_safe_rel_and_digest(
                                base_dir,
                                vp,
                                vsha,
                                &cand.candidate_id,
                                "ALRKV1 verifier",
                            )?;
                        }
                    }
                    FrozenModelArtifact::CompiledDomainIndexSpec {
                        skills_path,
                        skills_sha256,
                        ..
                    } => {
                        verify_safe_rel_and_digest(
                            base_dir,
                            &skills_path,
                            &skills_sha256,
                            &cand.candidate_id,
                            "compiled skills",
                        )?;
                    }
                    FrozenModelArtifact::CascadeRuntimeBundle {
                        skills_path,
                        skills_sha256,
                        artifact_path,
                        artifact_sha256,
                        verifier_path,
                        verifier_sha256,
                        ..
                    } => {
                        verify_safe_rel_and_digest(
                            base_dir,
                            &artifact_path,
                            &artifact_sha256,
                            &cand.candidate_id,
                            "ALRKA1 cascade artifact",
                        )?;
                        if let (Some(sp), Some(ssha)) = (&skills_path, &skills_sha256) {
                            verify_safe_rel_and_digest(
                                base_dir,
                                sp,
                                ssha,
                                &cand.candidate_id,
                                "cascade compiled skills",
                            )?;
                        }
                        if let (Some(vp), Some(vsha)) = (&verifier_path, &verifier_sha256) {
                            verify_safe_rel_and_digest(
                                base_dir,
                                vp,
                                vsha,
                                &cand.candidate_id,
                                "cascade ALRKV1 verifier",
                            )?;
                        }
                    }
                    FrozenModelArtifact::DynamicChoiceSpec {
                        verifier_path: Some(vp),
                        verifier_sha256: Some(vsha),
                        ..
                    } => {
                        verify_safe_rel_and_digest(
                            base_dir,
                            &vp,
                            &vsha,
                            &cand.candidate_id,
                            "ALRKV1 verifier",
                        )?;
                    }
                    FrozenModelArtifact::SemanticChoiceSpec {
                        representation_path,
                        representation_sha256,
                        verifier_path,
                        verifier_sha256,
                        ..
                    } => {
                        verify_safe_rel_and_digest(
                            base_dir,
                            &representation_path,
                            &representation_sha256,
                            &cand.candidate_id,
                            "ALRSR1 semantic representation",
                        )?;
                        if let (Some(vp), Some(vsha)) = (&verifier_path, &verifier_sha256) {
                            verify_safe_rel_and_digest(
                                base_dir,
                                vp,
                                vsha,
                                &cand.candidate_id,
                                "ALRKV1 verifier",
                            )?;
                        }
                    }
                    FrozenModelArtifact::SemanticNoulSpec {
                        representation_path,
                        representation_sha256,
                        ..
                    }
                    | FrozenModelArtifact::SemanticScoreSpec {
                        representation_path,
                        representation_sha256,
                        ..
                    } => {
                        verify_safe_rel_and_digest(
                            base_dir,
                            &representation_path,
                            &representation_sha256,
                            &cand.candidate_id,
                            "ALRSR1 semantic representation",
                        )?;
                    }
                    _ => {}
                }
            }
            let cal_path = base_dir.join(&cand.calibrator_path);
            let (cal_digest, _) = sha256_file(&cal_path)?;
            if cal_digest != cand.calibrator_sha256 {
                bail!(
                    "frozen calibrator hash mismatch for `{}`: expected `{}`, got `{cal_digest}`",
                    cand.candidate_id,
                    cand.calibrator_sha256
                );
            }
            if let (Some(t_rel), Some(t_hash)) =
                (&cand.teacher_artifact_path, &cand.teacher_artifact_sha256)
            {
                verify_safe_rel_path(t_rel)?;
                let tp = base_dir.join(t_rel);
                if tp.is_file() {
                    let (td, _) = sha256_file(&tp)?;
                    if &td != t_hash {
                        bail!("frozen teacher hash mismatch for `{}`", cand.candidate_id);
                    }
                }
            }
        }
        Ok(())
    }
}

fn verify_safe_rel_path(rel: &str) -> Result<()> {
    if rel.is_empty()
        || rel.contains("..")
        || rel.starts_with('/')
        || rel.starts_with('\\')
        || (rel.len() >= 2 && rel.as_bytes()[1] == b':')
    {
        bail!("unsafe relative path in frozen manifest: `{rel}`");
    }
    Ok(())
}

fn verify_safe_rel_and_digest(
    base_dir: &Path,
    rel: &str,
    expected_sha256: &str,
    candidate_id: &str,
    label: &str,
) -> Result<PathBuf> {
    verify_safe_rel_path(rel)?;
    let abs = resolve_rel_path(base_dir, rel);
    let (actual_sha, _) = sha256_file(&abs)
        .with_context(|| format!("missing {label} `{}` for `{candidate_id}`", abs.display()))?;
    if actual_sha != expected_sha256 {
        bail!(
            "{label} SHA-256 mismatch for `{candidate_id}`: expected `{expected_sha256}`, got `{actual_sha}`"
        );
    }
    Ok(abs)
}

fn load_semantic_repr_file(path: &Path) -> Result<SemanticCompilerModel> {
    let raw = std::fs::read(path)
        .with_context(|| format!("read semantic representation `{}`", path.display()))?;
    if raw.starts_with(b"ALRKA1\0\0") {
        let art = KnowledgeArtifact::from_bytes(&raw)?;
        return art.semantic_representation.ok_or_else(|| {
            anyhow::anyhow!(
                "ALRKA1 `{}` has no SemanticRepresentation section",
                path.display()
            )
        });
    }
    SemanticCompilerModel::from_bytes(&raw)
}

fn resolve_rel_path(base_dir: &Path, rel: &str) -> PathBuf {
    let normalized = rel.replace('\\', "/");
    let direct = base_dir.join(&normalized);
    if direct.exists() {
        return direct;
    }
    let mut cur = Some(base_dir);
    while let Some(dir) = cur {
        let candidate = dir.join(&normalized);
        if candidate.exists() {
            return candidate;
        }
        cur = dir.parent();
    }
    direct
}

/// Pure-Rust reproducible snapshot identifier compatible with Windows/Linux/macOS
/// (`<HEAD[:12]>-<sha256[:24] of tracked diff + untracked paths/digests>`).
pub fn compute_worktree_snapshot_id(repo_root: &Path) -> Result<(String, String)> {
    let head_out = std::process::Command::new("git")
        .arg("rev-parse")
        .arg("HEAD")
        .current_dir(repo_root)
        .output()
        .context("failed to invoke git rev-parse HEAD")?;
    if !head_out.status.success() {
        bail!("git rev-parse HEAD failed");
    }
    let head = String::from_utf8_lossy(&head_out.stdout).trim().to_string();
    let short = &head[..head.len().min(12)];

    let diff_out = std::process::Command::new("git")
        .args(["diff", "--binary", "--no-color"])
        .current_dir(repo_root)
        .output()?;
    let st_out = std::process::Command::new("git")
        .args(["status", "--porcelain=v1"])
        .current_dir(repo_root)
        .output()?;

    let mut untracked: Vec<String> = String::from_utf8_lossy(&st_out.stdout)
        .lines()
        .filter_map(|l| {
            let trimmed = l.trim();
            trimmed
                .strip_prefix("?? ")
                .map(|rest| rest.trim().to_string())
        })
        .collect();
    untracked.sort();

    let mut hasher = Sha256::new();
    hasher.update(&diff_out.stdout);
    hasher.update(b"\n---untracked---\n");
    for rel in untracked {
        let p = repo_root.join(&rel);
        if p.is_file() {
            if let Ok((digest, _)) = sha256_file(&p) {
                hasher.update(format!("== {rel}\n{digest}\n").as_bytes());
            }
        }
    }
    let digest = hex::encode(hasher.finalize());
    let snap = format!("{short}-{}", &digest[..24]);
    Ok((head, snap))
}

fn run_intent_classifier_eval<F>(
    items: &[crate::external_datasets::sealed_final_eval::UnlabeledEvalItem],
    calibrator: &Calibrator,
    oos_threshold: Option<f64>,
    mut predict_fn: F,
) -> (Vec<IntentFinalPrediction>, Vec<u128>)
where
    F: FnMut(&str) -> ClassifierPrediction,
{
    let mut preds = Vec::with_capacity(items.len());
    let mut lats = Vec::with_capacity(items.len());
    for item in items {
        let t0 = Instant::now();
        let p = predict_fn(&item.text);
        lats.push(t0.elapsed().as_micros());
        let cal_p = calibrator.apply(p.confidence);
        let abstained = oos_threshold.is_some_and(|thr| cal_p < thr);
        preds.push(IntentFinalPrediction {
            id: item.id.clone(),
            predicted_label: if abstained { None } else { Some(p.label) },
            raw_top_prob: p.confidence,
            calibrated_top_prob: cal_p,
            probs: p.probabilities,
            abstained,
        });
    }
    (preds, lats)
}

/// Optional callback signature for encoding texts with E5 when evaluating a frozen DenseE5Linear candidate.
pub type E5EncodeBatchFn<'a> = &'a dyn Fn(&[String], &str, &str) -> Result<Vec<Vec<f32>>>;

/// Execute read-only single-shot final evaluation for every candidate inside a frozen manifest.
///
/// Guarantees:
/// * Verifies manifest and artifact SHA-256 hashes before touching final test files.
/// * Enforces single-shot partition guard in `evaluation-ledger.json` unless `allow_rerun = true`.
/// * Never trains models, adjusts thresholds, fits calibrators, or updates learning stores.
pub fn evaluate_submission_manifest(
    manifest_path: &Path,
    handle: &FinalEvalHandle,
    allow_rerun: bool,
    e5_encoder: Option<E5EncodeBatchFn<'_>>,
) -> Result<Vec<FullFinalEvalReport>> {
    let manifest = FrozenSubmissionManifest::load(manifest_path)?;
    let base_dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));
    manifest.verify_files(base_dir)?;

    let mut unique_datasets = BTreeSet::new();
    for cand in &manifest.candidates {
        if unique_datasets.insert(cand.dataset_id.clone()) {
            handle.guard_single_shot(&cand.dataset_id, allow_rerun)?;
        }
    }

    let mut pending_ledger = Vec::with_capacity(manifest.candidates.len());
    let mut reports = Vec::with_capacity(manifest.candidates.len());
    for cand in &manifest.candidates {
        let art_path = base_dir.join(&cand.artifact_path);
        let art_bytes = std::fs::read(&art_path)?;
        let artifact: FrozenModelArtifact = serde_json::from_slice(&art_bytes)?;
        let cal_path = base_dir.join(&cand.calibrator_path);
        let cal_file: FrozenCalibratorArtifact =
            serde_json::from_slice(&std::fs::read(&cal_path)?)?;

        let report = match eval_any_frozen_model_artifact(
            cand,
            &manifest.manifest_sha256,
            base_dir,
            &cal_file.calibrator,
            artifact,
            handle,
            e5_encoder,
        )? {
            Ok(r) => r,
            Err(reason) => bail!(
                "candidate `{}` is unsupported in legacy evaluate_submission_manifest: {reason}",
                cand.candidate_id
            ),
        };

        pending_ledger.push(FinalEvalLedgerEntry {
            dataset_id: report.dataset_id.clone(),
            candidate_id: report.candidate_id.clone(),
            submission_manifest_sha256: manifest.manifest_sha256.clone(),
            dataset_manifest_sha256: report.dataset_manifest_sha256.clone(),
            population_total: report.population_total,
            evaluated_at: report.evaluated_at.clone(),
            allow_rerun_flag: allow_rerun,
        });
        reports.push(report);
    }

    for entry in pending_ledger {
        handle.record_evaluation(entry)?;
    }

    Ok(reports)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CandidateEvalStatus {
    Evaluated,
    VerifiedOnly,
    Unsupported,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateInspection {
    pub path: String,
    pub format: String,
    pub sha256: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dataset_id: Option<String>,
    pub capabilities: Vec<String>,
    pub evaluable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsupported_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluatorCandidateOutcome {
    pub candidate_id: String,
    pub dataset_id: String,
    pub manifest_format: String,
    pub artifact_format: String,
    pub status: CandidateEvalStatus,
    pub declared_capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsupported_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_sha256: Option<String>,
    pub input_files_unchanged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<FullFinalEvalReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnifiedEvalResult {
    pub schema: u32,
    pub manifest_format: String,
    pub manifest_sha256: String,
    pub ledger_recorded: bool,
    pub input_files_unchanged: bool,
    pub evaluated_count: usize,
    pub unsupported_count: usize,
    pub outcomes: Vec<EvaluatorCandidateOutcome>,
    pub reports: Vec<FullFinalEvalReport>,
}

#[derive(Debug, Deserialize)]
struct V8BinaryCandidateSpec {
    candidate_id: String,
    dataset_id: String,
    artifact_path: String,
    artifact_sha256: String,
    #[serde(default)]
    artifact_bytes: Option<u64>,
    #[serde(default)]
    verifier_path: Option<String>,
    #[serde(default)]
    verifier_sha256: Option<String>,
    #[serde(default)]
    verifier_bytes: Option<u64>,
    #[serde(default)]
    calibrator_path: Option<String>,
    #[serde(default)]
    calibrator_sha256: Option<String>,
    #[serde(default)]
    known_intents: Option<BTreeSet<String>>,
    #[serde(default)]
    oos_threshold: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct V8BinaryManifest {
    #[serde(default)]
    candidates: Vec<V8BinaryCandidateSpec>,
}

#[derive(Debug, Deserialize)]
struct V8FileManifestEntry {
    path: String,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    bytes: Option<u64>,
    #[serde(default)]
    sha256: Option<String>,
}

#[derive(Debug, Deserialize)]
struct V8FilesBundleManifest {
    #[serde(default)]
    candidate: Option<String>,
    #[serde(default)]
    files: Vec<V8FileManifestEntry>,
}

/// Inspect a candidate artifact or JSON descriptor without mutating anything.
pub fn inspect_candidate_file(path: &Path) -> Result<CandidateInspection> {
    let (sha256, bytes) =
        sha256_file(path).with_context(|| format!("inspect candidate {}", path.display()))?;
    let raw = std::fs::read(path)?;
    let path_str = path.display().to_string();

    if raw.starts_with(b"ALRKA1\0\0") {
        return match KnowledgeArtifact::from_bytes(&raw) {
            Ok(art) => Ok(CandidateInspection {
                path: path_str,
                format: "alrka1".to_string(),
                sha256,
                bytes,
                artifact_id: Some(art.provenance.artifact_id.clone()),
                dataset_id: Some(art.provenance.dataset_id.clone()),
                capabilities: art
                    .capabilities
                    .iter()
                    .map(|c| c.as_str().to_string())
                    .collect(),
                evaluable: true,
                unsupported_reason: None,
            }),
            Err(err) => Ok(CandidateInspection {
                path: path_str,
                format: "alrka1".to_string(),
                sha256,
                bytes,
                artifact_id: None,
                dataset_id: None,
                capabilities: Vec::new(),
                evaluable: false,
                unsupported_reason: Some(format!("unreadable ALRKA1 artifact: {err}")),
            }),
        };
    }

    if raw.starts_with(b"ALRCS1\0\0") {
        return match CompressedSparseClassifier::from_binary_bytes(&raw) {
            Ok(_) => Ok(CandidateInspection {
                path: path_str,
                format: "alrcs1".to_string(),
                sha256,
                bytes,
                artifact_id: None,
                dataset_id: None,
                capabilities: vec!["compressed".to_string(), "choice".to_string()],
                evaluable: true,
                unsupported_reason: None,
            }),
            Err(err) => Ok(CandidateInspection {
                path: path_str,
                format: "alrcs1".to_string(),
                sha256,
                bytes,
                artifact_id: None,
                dataset_id: None,
                capabilities: Vec::new(),
                evaluable: false,
                unsupported_reason: Some(format!("unreadable ALRCS1 artifact: {err}")),
            }),
        };
    }

    if raw.starts_with(b"ALRCS2\0\0") {
        return match CompressedSparseV2::from_binary_bytes(&raw) {
            Ok(_) => Ok(CandidateInspection {
                path: path_str,
                format: "alrcs2".to_string(),
                sha256,
                bytes,
                artifact_id: None,
                dataset_id: None,
                capabilities: vec!["compressed".to_string(), "choice".to_string()],
                evaluable: true,
                unsupported_reason: None,
            }),
            Err(err) => Ok(CandidateInspection {
                path: path_str,
                format: "alrcs2".to_string(),
                sha256,
                bytes,
                artifact_id: None,
                dataset_id: None,
                capabilities: Vec::new(),
                evaluable: false,
                unsupported_reason: Some(format!("unreadable ALRCS2 artifact: {err}")),
            }),
        };
    }

    if raw.starts_with(b"ALRKV1\0\0") {
        return match CompactVerifier::from_bytes(&raw) {
            Ok(_) => Ok(CandidateInspection {
                path: path_str,
                format: "alrkv1".to_string(),
                sha256,
                bytes,
                artifact_id: None,
                dataset_id: None,
                capabilities: vec!["compact_verification".to_string()],
                evaluable: true,
                unsupported_reason: None,
            }),
            Err(err) => Ok(CandidateInspection {
                path: path_str,
                format: "alrkv1".to_string(),
                sha256,
                bytes,
                artifact_id: None,
                dataset_id: None,
                capabilities: Vec::new(),
                evaluable: false,
                unsupported_reason: Some(format!("unreadable ALRKV1 verifier: {err}")),
            }),
        };
    }

    if raw.starts_with(SEMANTIC_REPR_MAGIC) {
        return match SemanticCompilerModel::from_bytes(&raw) {
            Ok(_) => Ok(CandidateInspection {
                path: path_str,
                format: "alrsr1".to_string(),
                sha256,
                bytes,
                artifact_id: None,
                dataset_id: None,
                capabilities: vec![
                    "dynamic_choice".to_string(),
                    "semantic_representation".to_string(),
                ],
                evaluable: true,
                unsupported_reason: None,
            }),
            Err(err) => Ok(CandidateInspection {
                path: path_str,
                format: "alrsr1".to_string(),
                sha256,
                bytes,
                artifact_id: None,
                dataset_id: None,
                capabilities: Vec::new(),
                evaluable: false,
                unsupported_reason: Some(format!("unreadable ALRSR1 representation: {err}")),
            }),
        };
    }

    if let Ok(art) = serde_json::from_slice::<FrozenModelArtifact>(&raw) {
        let (fmt, ds, caps, eval_ok, reason) = match &art {
            FrozenModelArtifact::SparseLinear { dataset_id, .. } => (
                "frozen_sparse_linear",
                Some(dataset_id.clone()),
                vec!["choice", "sparse_linear"],
                true,
                None,
            ),
            FrozenModelArtifact::DenseE5Linear { dataset_id, .. } => (
                "frozen_dense_e5_linear",
                Some(dataset_id.clone()),
                vec!["choice", "semantic_embedding"],
                true,
                None,
            ),
            FrozenModelArtifact::NoulBinarySparse { dataset_id, .. } => (
                "frozen_noul_binary_sparse",
                Some(dataset_id.clone()),
                vec!["noul", "binary"],
                true,
                None,
            ),
            FrozenModelArtifact::CompressedSparse { dataset_id, .. } => (
                "frozen_compressed_sparse",
                Some(dataset_id.clone()),
                vec!["choice", "compressed"],
                true,
                None,
            ),
            FrozenModelArtifact::CompressedBinaryRef { dataset_id, .. } => (
                "compressed_binary_ref_alrcs1",
                Some(dataset_id.clone()),
                vec!["choice", "compressed"],
                true,
                None,
            ),
            FrozenModelArtifact::OpenWorldLayeredSparse { dataset_id, .. } => (
                "open_world_layered_sparse",
                Some(dataset_id.clone()),
                vec!["choice", "open_world"],
                true,
                None,
            ),
            FrozenModelArtifact::IndexedSkillBank { dataset_id, .. } => (
                "indexed_skill_bank",
                Some(dataset_id.clone()),
                vec!["choice", "open_world", "indexed_skills"],
                true,
                None,
            ),
            FrozenModelArtifact::OrdinalScore { dataset_id, .. } => (
                "ordinal_score",
                Some(dataset_id.clone()),
                vec!["score", "ordinal"],
                true,
                None,
            ),
            FrozenModelArtifact::CompressedSparseV2Ref { dataset_id, .. } => (
                "compressed_sparse_v2_alrcs2",
                Some(dataset_id.clone()),
                vec!["choice", "compressed"],
                true,
                None,
            ),
            FrozenModelArtifact::KnowledgeArtifactRef { dataset_id, .. } => (
                "knowledge_artifact_alrka1",
                Some(dataset_id.clone()),
                vec!["choice", "alrka1"],
                true,
                None,
            ),
            FrozenModelArtifact::CompiledDomainIndexSpec { dataset_id, .. } => (
                "compiled_domain_index",
                Some(dataset_id.clone()),
                vec!["choice", "open_world", "compiled_domain_index"],
                true,
                None,
            ),
            FrozenModelArtifact::DynamicChoiceSpec { dataset_id, .. } => (
                "dynamic_choice",
                Some(dataset_id.clone()),
                vec!["choice", "dynamic_choice"],
                true,
                None,
            ),
            FrozenModelArtifact::SemanticChoiceSpec { dataset_id, .. } => (
                "semantic_choice",
                Some(dataset_id.clone()),
                vec!["choice", "dynamic_choice", "semantic_representation"],
                true,
                None,
            ),
            FrozenModelArtifact::DynamicScoreSpec { dataset_id, .. } => (
                "dynamic_score",
                Some(dataset_id.clone()),
                vec!["score", "dynamic_score"],
                true,
                None,
            ),
            FrozenModelArtifact::SemanticScoreSpec { dataset_id, .. } => (
                "semantic_score",
                Some(dataset_id.clone()),
                vec!["score", "dynamic_score", "semantic_representation"],
                true,
                None,
            ),
            FrozenModelArtifact::NoulFourStateEvidence { dataset_id } => (
                "noul_four_state_evidence",
                Some(dataset_id.clone()),
                vec!["noul", "four_state_evidence"],
                true,
                None,
            ),
            FrozenModelArtifact::SemanticNoulSpec { dataset_id, .. } => (
                "semantic_noul",
                Some(dataset_id.clone()),
                vec!["noul", "four_state_evidence", "semantic_representation"],
                true,
                None,
            ),
            FrozenModelArtifact::PredicateExprSpec { dataset_id, .. } => (
                "predicate_expr",
                Some(dataset_id.clone()),
                vec!["noul", "deterministic_predicate"],
                true,
                None,
            ),
            FrozenModelArtifact::CascadeRuntimeBundle { dataset_id, .. } => (
                "cascade_runtime_bundle",
                Some(dataset_id.clone()),
                vec!["choice", "cascade_t2_t3", "open_world"],
                true,
                None,
            ),
            FrozenModelArtifact::UnsupportedArtifact {
                dataset_id,
                artifact_kind,
                reason,
            } => (
                artifact_kind.as_str(),
                Some(dataset_id.clone()),
                vec![],
                false,
                Some(reason.clone()),
            ),
        };
        return Ok(CandidateInspection {
            path: path_str,
            format: fmt.to_string(),
            sha256,
            bytes,
            artifact_id: None,
            dataset_id: ds,
            capabilities: caps.into_iter().map(str::to_string).collect(),
            evaluable: eval_ok,
            unsupported_reason: reason,
        });
    }

    if let Ok(skills) = serde_json::from_slice::<Vec<CompiledSkill>>(&raw) {
        let domain = skills.first().map(|s| s.domain.clone());
        return Ok(CandidateInspection {
            path: path_str,
            format: "compiled_skills_json".to_string(),
            sha256,
            bytes,
            artifact_id: None,
            dataset_id: domain,
            capabilities: vec!["compiled_domain_index".to_string(), "choice".to_string()],
            evaluable: true,
            unsupported_reason: None,
        });
    }

    let format = if raw.len() >= 8 && raw[..6].iter().all(|b| b.is_ascii_alphanumeric()) {
        format!(
            "binary_{}",
            String::from_utf8_lossy(&raw[..8]).trim_end_matches('\0')
        )
    } else if serde_json::from_slice::<serde_json::Value>(&raw).is_ok() {
        "json_unknown".to_string()
    } else {
        "binary_unknown".to_string()
    };

    Ok(CandidateInspection {
        path: path_str,
        format: format.clone(),
        sha256,
        bytes,
        artifact_id: None,
        dataset_id: None,
        capabilities: Vec::new(),
        evaluable: false,
        unsupported_reason: Some(format!(
            "unsupported artifact format `{format}`; no evaluator adapter registered"
        )),
    })
}

/// Evaluate any V5, V6, V8.3, V8.4, V8.5, or V8.6–V8.8 snapshot manifest in read-only mode.
///
/// * When `handle` is `Some(h)`, executes predictions against isolated partitions without
///   mutating any input file and records ledger entries only for evaluated candidates.
/// * When `handle` is `None` (`--verify-only`), validates hashes/capabilities cleanly without
///   opening final test data or consuming single-shot ledger entries.
pub fn evaluate_submission_manifest_v2(
    manifest_path: &Path,
    handle: Option<&FinalEvalHandle>,
    allow_rerun: bool,
    e5_encoder: Option<E5EncodeBatchFn<'_>>,
) -> Result<UnifiedEvalResult> {
    let base_dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));
    let raw_manifest = std::fs::read(manifest_path).with_context(|| {
        format!(
            "failed to read submission manifest {}",
            manifest_path.display()
        )
    })?;
    let mut watched_hashes: BTreeMap<PathBuf, String> = BTreeMap::new();
    record_file_hash(&mut watched_hashes, manifest_path)?;

    if serde_json::from_slice::<FrozenSubmissionManifest>(&raw_manifest).is_ok() {
        let manifest = FrozenSubmissionManifest::load(manifest_path)?;
        manifest.verify_files(base_dir)?;
        for c in &manifest.candidates {
            record_rel_hash(&mut watched_hashes, base_dir, &c.artifact_path)?;
            record_rel_hash(&mut watched_hashes, base_dir, &c.calibrator_path)?;
            if let Some(t) = &c.teacher_artifact_path {
                let _ = record_rel_hash(&mut watched_hashes, base_dir, t);
            }
        }

        let mut guarded = BTreeSet::new();
        let mut outcomes = Vec::with_capacity(manifest.candidates.len());
        let mut reports = Vec::new();
        let mut pending_ledger = Vec::new();

        for cand in &manifest.candidates {
            let art_path = resolve_rel_path(base_dir, &cand.artifact_path);
            let art_bytes = std::fs::read(&art_path)?;
            let cal_path = resolve_rel_path(base_dir, &cand.calibrator_path);
            let cal_file: FrozenCalibratorArtifact =
                serde_json::from_slice(&std::fs::read(&cal_path)?)?;
            let insp = inspect_candidate_file(&art_path)?;

            if !insp.evaluable {
                outcomes.push(EvaluatorCandidateOutcome {
                    candidate_id: cand.candidate_id.clone(),
                    dataset_id: cand.dataset_id.clone(),
                    manifest_format: "v5_v6_frozen_manifest".to_string(),
                    artifact_format: insp.format,
                    status: CandidateEvalStatus::Unsupported,
                    declared_capabilities: insp.capabilities,
                    unsupported_reason: insp.unsupported_reason,
                    verified_sha256: Some(cand.artifact_sha256.clone()),
                    input_files_unchanged: true,
                    report: None,
                });
                continue;
            }

            let Some(eval_handle) = handle else {
                outcomes.push(EvaluatorCandidateOutcome {
                    candidate_id: cand.candidate_id.clone(),
                    dataset_id: cand.dataset_id.clone(),
                    manifest_format: "v5_v6_frozen_manifest".to_string(),
                    artifact_format: insp.format,
                    status: CandidateEvalStatus::VerifiedOnly,
                    declared_capabilities: insp.capabilities,
                    unsupported_reason: None,
                    verified_sha256: Some(cand.artifact_sha256.clone()),
                    input_files_unchanged: true,
                    report: None,
                });
                continue;
            };

            let artifact: FrozenModelArtifact = match serde_json::from_slice(&art_bytes) {
                Ok(a) => a,
                Err(err) => {
                    outcomes.push(EvaluatorCandidateOutcome {
                        candidate_id: cand.candidate_id.clone(),
                        dataset_id: cand.dataset_id.clone(),
                        manifest_format: "v5_v6_frozen_manifest".to_string(),
                        artifact_format: insp.format,
                        status: CandidateEvalStatus::Unsupported,
                        declared_capabilities: insp.capabilities,
                        unsupported_reason: Some(format!("unreadable artifact JSON: {err}")),
                        verified_sha256: Some(cand.artifact_sha256.clone()),
                        input_files_unchanged: true,
                        report: None,
                    });
                    continue;
                }
            };

            if matches!(artifact, FrozenModelArtifact::DenseE5Linear { .. }) && e5_encoder.is_none()
            {
                outcomes.push(EvaluatorCandidateOutcome {
                    candidate_id: cand.candidate_id.clone(),
                    dataset_id: cand.dataset_id.clone(),
                    manifest_format: "v5_v6_frozen_manifest".to_string(),
                    artifact_format: insp.format,
                    status: CandidateEvalStatus::Unsupported,
                    declared_capabilities: insp.capabilities,
                    unsupported_reason: Some(
                        "DenseE5Linear requires --features onnx E5 encoder support".to_string(),
                    ),
                    verified_sha256: Some(cand.artifact_sha256.clone()),
                    input_files_unchanged: true,
                    report: None,
                });
                continue;
            }

            if guarded.insert(cand.dataset_id.clone()) {
                eval_handle.guard_single_shot(&cand.dataset_id, allow_rerun)?;
            }

            let maybe_report = match eval_any_frozen_model_artifact(
                cand,
                &manifest.manifest_sha256,
                base_dir,
                &cal_file.calibrator,
                artifact,
                eval_handle,
                e5_encoder,
            )? {
                Ok(r) => r,
                Err(reason) => {
                    outcomes.push(EvaluatorCandidateOutcome {
                        candidate_id: cand.candidate_id.clone(),
                        dataset_id: cand.dataset_id.clone(),
                        manifest_format: "v5_v6_frozen_manifest".to_string(),
                        artifact_format: insp.format,
                        status: CandidateEvalStatus::Unsupported,
                        declared_capabilities: insp.capabilities,
                        unsupported_reason: Some(reason),
                        verified_sha256: Some(cand.artifact_sha256.clone()),
                        input_files_unchanged: true,
                        report: None,
                    });
                    continue;
                }
            };

            pending_ledger.push(FinalEvalLedgerEntry {
                dataset_id: maybe_report.dataset_id.clone(),
                candidate_id: maybe_report.candidate_id.clone(),
                submission_manifest_sha256: manifest.manifest_sha256.clone(),
                dataset_manifest_sha256: maybe_report.dataset_manifest_sha256.clone(),
                population_total: maybe_report.population_total,
                evaluated_at: maybe_report.evaluated_at.clone(),
                allow_rerun_flag: allow_rerun,
            });
            reports.push(maybe_report.clone());
            outcomes.push(EvaluatorCandidateOutcome {
                candidate_id: cand.candidate_id.clone(),
                dataset_id: cand.dataset_id.clone(),
                manifest_format: "v5_v6_frozen_manifest".to_string(),
                artifact_format: insp.format,
                status: CandidateEvalStatus::Evaluated,
                declared_capabilities: insp.capabilities,
                unsupported_reason: None,
                verified_sha256: Some(cand.artifact_sha256.clone()),
                input_files_unchanged: true,
                report: Some(maybe_report),
            });
        }

        let ledger_recorded = if let Some(eval_handle) = handle {
            let any = !pending_ledger.is_empty();
            for entry in pending_ledger {
                eval_handle.record_evaluation(entry)?;
            }
            any
        } else {
            false
        };

        verify_unchanged_inputs(&mut outcomes, &watched_hashes)?;
        let evaluated_count = outcomes
            .iter()
            .filter(|o| o.status == CandidateEvalStatus::Evaluated)
            .count();
        let unsupported_count = outcomes
            .iter()
            .filter(|o| o.status == CandidateEvalStatus::Unsupported)
            .count();
        return Ok(UnifiedEvalResult {
            schema: 1,
            manifest_format: "v5_v6_frozen_manifest".to_string(),
            manifest_sha256: manifest.manifest_sha256,
            ledger_recorded,
            input_files_unchanged: true,
            evaluated_count,
            unsupported_count,
            outcomes,
            reports,
        });
    }

    let manifest_sha256 = sha256_hex(&raw_manifest);

    // Format 2: V8.3 / V8.4 candidate table (`candidates` pointing to .alrka / .alrcs* / .alrkv).
    if let Ok(v8_bin) = serde_json::from_slice::<V8BinaryManifest>(&raw_manifest) {
        if !v8_bin.candidates.is_empty() {
            let mut guarded = BTreeSet::new();
            let mut outcomes = Vec::with_capacity(v8_bin.candidates.len());
            let mut reports = Vec::new();
            let mut pending_ledger = Vec::new();

            for cand in &v8_bin.candidates {
                let art_abs = verify_safe_rel_and_digest(
                    base_dir,
                    &cand.artifact_path,
                    &cand.artifact_sha256,
                    &cand.candidate_id,
                    "V8 frozen artifact",
                )?;
                record_file_hash(&mut watched_hashes, &art_abs)?;
                let (actual_sha, actual_bytes) = sha256_file(&art_abs)?;
                if let Some(expected_len) = cand.artifact_bytes {
                    if actual_bytes != expected_len {
                        bail!(
                            "artifact byte length mismatch for `{}`: expected {expected_len}, got {actual_bytes}",
                            cand.candidate_id
                        );
                    }
                }
                let verifier = if let (Some(vp), Some(vsha)) =
                    (&cand.verifier_path, &cand.verifier_sha256)
                {
                    let v_abs = verify_safe_rel_and_digest(
                        base_dir,
                        vp,
                        vsha,
                        &cand.candidate_id,
                        "V8 external ALRKV1 verifier",
                    )?;
                    record_file_hash(&mut watched_hashes, &v_abs)?;
                    let (v_dig, v_len) = sha256_file(&v_abs)?;
                    if let Some(expected_vlen) = cand.verifier_bytes {
                        if v_len != expected_vlen {
                            bail!(
                                "verifier byte length mismatch for `{}`: expected {expected_vlen}, got {v_len}",
                                cand.candidate_id
                            );
                        }
                    }
                    let _ = v_dig;
                    Some(CompactVerifier::from_bytes(&std::fs::read(&v_abs)?)?)
                } else {
                    None
                };

                let cal_opt = if let (Some(cp), Some(csha)) =
                    (&cand.calibrator_path, &cand.calibrator_sha256)
                {
                    let c_abs = verify_safe_rel_and_digest(
                        base_dir,
                        cp,
                        csha,
                        &cand.candidate_id,
                        "V8 calibrator",
                    )?;
                    record_file_hash(&mut watched_hashes, &c_abs)?;
                    let cf: FrozenCalibratorArtifact =
                        serde_json::from_slice(&std::fs::read(&c_abs)?)?;
                    Some(cf.calibrator)
                } else {
                    None
                };

                let insp = inspect_candidate_file(&art_abs)?;
                if !insp.evaluable {
                    outcomes.push(EvaluatorCandidateOutcome {
                        candidate_id: cand.candidate_id.clone(),
                        dataset_id: cand.dataset_id.clone(),
                        manifest_format: "v8_binary_manifest".to_string(),
                        artifact_format: insp.format,
                        status: CandidateEvalStatus::Unsupported,
                        declared_capabilities: insp.capabilities,
                        unsupported_reason: insp.unsupported_reason,
                        verified_sha256: Some(actual_sha),
                        input_files_unchanged: true,
                        report: None,
                    });
                    continue;
                }

                let Some(eval_handle) = handle else {
                    outcomes.push(EvaluatorCandidateOutcome {
                        candidate_id: cand.candidate_id.clone(),
                        dataset_id: cand.dataset_id.clone(),
                        manifest_format: "v8_binary_manifest".to_string(),
                        artifact_format: insp.format,
                        status: CandidateEvalStatus::VerifiedOnly,
                        declared_capabilities: insp.capabilities,
                        unsupported_reason: None,
                        verified_sha256: Some(actual_sha),
                        input_files_unchanged: true,
                        report: None,
                    });
                    continue;
                };

                if guarded.insert(cand.dataset_id.clone()) {
                    eval_handle.guard_single_shot(&cand.dataset_id, allow_rerun)?;
                }

                let art_bytes = std::fs::read(&art_abs)?;
                let eval_res = eval_binary_candidate_bytes(
                    &cand.candidate_id,
                    &cand.dataset_id,
                    &manifest_sha256,
                    &art_bytes,
                    actual_bytes,
                    verifier,
                    cal_opt.as_ref(),
                    cand.known_intents.as_ref(),
                    cand.oos_threshold,
                    eval_handle,
                )?;
                match eval_res {
                    Ok(report) => {
                        pending_ledger.push(FinalEvalLedgerEntry {
                            dataset_id: report.dataset_id.clone(),
                            candidate_id: report.candidate_id.clone(),
                            submission_manifest_sha256: manifest_sha256.clone(),
                            dataset_manifest_sha256: report.dataset_manifest_sha256.clone(),
                            population_total: report.population_total,
                            evaluated_at: report.evaluated_at.clone(),
                            allow_rerun_flag: allow_rerun,
                        });
                        reports.push(report.clone());
                        outcomes.push(EvaluatorCandidateOutcome {
                            candidate_id: cand.candidate_id.clone(),
                            dataset_id: cand.dataset_id.clone(),
                            manifest_format: "v8_binary_manifest".to_string(),
                            artifact_format: insp.format,
                            status: CandidateEvalStatus::Evaluated,
                            declared_capabilities: insp.capabilities,
                            unsupported_reason: None,
                            verified_sha256: Some(actual_sha),
                            input_files_unchanged: true,
                            report: Some(report),
                        });
                    }
                    Err(reason) => {
                        outcomes.push(EvaluatorCandidateOutcome {
                            candidate_id: cand.candidate_id.clone(),
                            dataset_id: cand.dataset_id.clone(),
                            manifest_format: "v8_binary_manifest".to_string(),
                            artifact_format: insp.format,
                            status: CandidateEvalStatus::Unsupported,
                            declared_capabilities: insp.capabilities,
                            unsupported_reason: Some(reason),
                            verified_sha256: Some(actual_sha),
                            input_files_unchanged: true,
                            report: None,
                        });
                    }
                }
            }

            let ledger_recorded = if let Some(eval_handle) = handle {
                let any = !pending_ledger.is_empty();
                for entry in pending_ledger {
                    eval_handle.record_evaluation(entry)?;
                }
                any
            } else {
                false
            };

            verify_unchanged_inputs(&mut outcomes, &watched_hashes)?;
            let evaluated_count = outcomes
                .iter()
                .filter(|o| o.status == CandidateEvalStatus::Evaluated)
                .count();
            let unsupported_count = outcomes
                .iter()
                .filter(|o| o.status == CandidateEvalStatus::Unsupported)
                .count();
            return Ok(UnifiedEvalResult {
                schema: 1,
                manifest_format: "v8_binary_manifest".to_string(),
                manifest_sha256,
                ledger_recorded,
                input_files_unchanged: true,
                evaluated_count,
                unsupported_count,
                outcomes,
                reports,
            });
        }
    }

    // Format 3 & 4: V8.5 continual manifest or V8.6/V8.7/V8.8 snapshot/governance manifest (`files: [...]`).
    let mut outcomes = Vec::new();
    let mut reports = Vec::new();
    let mut pending_ledger = Vec::new();
    let mut manifest_format = "v8_snapshot_manifest".to_string();

    if let Ok(bundle) = serde_json::from_slice::<V8FilesBundleManifest>(&raw_manifest) {
        let mut found_executable = false;
        let bundle_id = bundle
            .candidate
            .clone()
            .unwrap_or_else(|| "v8_bundle".to_string());

        for entry in &bundle.files {
            verify_safe_rel_path(&entry.path)?;
            let abs = resolve_rel_path(base_dir, &entry.path);
            if !abs.is_file() {
                bail!(
                    "missing file `{}` declared in V8 bundle manifest",
                    entry.path
                );
            }
            let (actual_sha, actual_bytes) = sha256_file(&abs)?;
            if let Some(exp_sha) = &entry.sha256 {
                if &actual_sha != exp_sha {
                    bail!(
                        "SHA-256 mismatch for `{}`: expected `{exp_sha}`, got `{actual_sha}`",
                        entry.path
                    );
                }
            }
            if let Some(exp_len) = entry.bytes {
                if actual_bytes != exp_len {
                    bail!(
                        "byte length mismatch for `{}`: expected {exp_len}, got {actual_bytes}",
                        entry.path
                    );
                }
            }
            record_file_hash(&mut watched_hashes, &abs)?;

            let ext = abs
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let is_binary_candidate = matches!(ext.as_str(), "alrka" | "alrcs1" | "alrcs2");
            if is_binary_candidate {
                found_executable = true;
                manifest_format = "v8_5_continual_manifest".to_string();
                let insp = inspect_candidate_file(&abs)?;
                let cid = insp
                    .artifact_id
                    .clone()
                    .unwrap_or_else(|| bundle_id.clone());
                let ds = insp.dataset_id.clone().unwrap_or_default();

                if !insp.evaluable {
                    outcomes.push(EvaluatorCandidateOutcome {
                        candidate_id: cid,
                        dataset_id: ds,
                        manifest_format: manifest_format.clone(),
                        artifact_format: insp.format,
                        status: CandidateEvalStatus::Unsupported,
                        declared_capabilities: insp.capabilities,
                        unsupported_reason: insp.unsupported_reason,
                        verified_sha256: Some(actual_sha),
                        input_files_unchanged: true,
                        report: None,
                    });
                    continue;
                }

                let Some(eval_handle) = handle else {
                    outcomes.push(EvaluatorCandidateOutcome {
                        candidate_id: cid,
                        dataset_id: ds,
                        manifest_format: manifest_format.clone(),
                        artifact_format: insp.format,
                        status: CandidateEvalStatus::VerifiedOnly,
                        declared_capabilities: insp.capabilities,
                        unsupported_reason: None,
                        verified_sha256: Some(actual_sha),
                        input_files_unchanged: true,
                        report: None,
                    });
                    continue;
                };

                if ds.is_empty() || eval_handle.dataset_manifest(&ds).is_err() {
                    outcomes.push(EvaluatorCandidateOutcome {
                        candidate_id: cid,
                        dataset_id: ds.clone(),
                        manifest_format: manifest_format.clone(),
                        artifact_format: insp.format,
                        status: CandidateEvalStatus::Unsupported,
                        declared_capabilities: insp.capabilities,
                        unsupported_reason: Some(format!(
                            "artifact provenance dataset `{ds}` has no matching sealed/final partition under eval root"
                        )),
                        verified_sha256: Some(actual_sha),
                        input_files_unchanged: true,
                        report: None,
                    });
                    continue;
                }

                eval_handle.guard_single_shot(&ds, allow_rerun)?;
                let bytes = std::fs::read(&abs)?;
                match eval_binary_candidate_bytes(
                    &cid,
                    &ds,
                    &manifest_sha256,
                    &bytes,
                    actual_bytes,
                    None,
                    None,
                    None,
                    None,
                    eval_handle,
                )? {
                    Ok(report) => {
                        pending_ledger.push(FinalEvalLedgerEntry {
                            dataset_id: report.dataset_id.clone(),
                            candidate_id: report.candidate_id.clone(),
                            submission_manifest_sha256: manifest_sha256.clone(),
                            dataset_manifest_sha256: report.dataset_manifest_sha256.clone(),
                            population_total: report.population_total,
                            evaluated_at: report.evaluated_at.clone(),
                            allow_rerun_flag: allow_rerun,
                        });
                        reports.push(report.clone());
                        outcomes.push(EvaluatorCandidateOutcome {
                            candidate_id: cid,
                            dataset_id: ds,
                            manifest_format: manifest_format.clone(),
                            artifact_format: insp.format,
                            status: CandidateEvalStatus::Evaluated,
                            declared_capabilities: insp.capabilities,
                            unsupported_reason: None,
                            verified_sha256: Some(actual_sha),
                            input_files_unchanged: true,
                            report: Some(report),
                        });
                    }
                    Err(reason) => {
                        outcomes.push(EvaluatorCandidateOutcome {
                            candidate_id: cid,
                            dataset_id: ds,
                            manifest_format: manifest_format.clone(),
                            artifact_format: insp.format,
                            status: CandidateEvalStatus::Unsupported,
                            declared_capabilities: insp.capabilities,
                            unsupported_reason: Some(reason),
                            verified_sha256: Some(actual_sha),
                            input_files_unchanged: true,
                            report: None,
                        });
                    }
                }
            } else {
                let _ = entry.role.as_deref();
            }
        }

        if !found_executable {
            outcomes.push(EvaluatorCandidateOutcome {
                candidate_id: bundle_id,
                dataset_id: "none".to_string(),
                manifest_format: manifest_format.clone(),
                artifact_format: "governance_or_evidence_bundle".to_string(),
                status: CandidateEvalStatus::Unsupported,
                declared_capabilities: Vec::new(),
                unsupported_reason: Some(
                    "manifest is a governance/evidence/release bundle without executable prediction artifacts"
                        .to_string(),
                ),
                verified_sha256: Some(manifest_sha256.clone()),
                input_files_unchanged: true,
                report: None,
            });
        }
    } else {
        outcomes.push(EvaluatorCandidateOutcome {
            candidate_id: manifest_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_string(),
            dataset_id: "unknown".to_string(),
            manifest_format: "unknown_manifest".to_string(),
            artifact_format: "unknown".to_string(),
            status: CandidateEvalStatus::Unsupported,
            declared_capabilities: Vec::new(),
            unsupported_reason: Some(
                "unrecognized manifest schema; expected V5/V6 FrozenSubmissionManifest or V8 candidate/bundle manifest"
                    .to_string(),
            ),
            verified_sha256: Some(manifest_sha256.clone()),
            input_files_unchanged: true,
            report: None,
        });
    }

    let ledger_recorded = if let Some(eval_handle) = handle {
        let any = !pending_ledger.is_empty();
        for entry in pending_ledger {
            eval_handle.record_evaluation(entry)?;
        }
        any
    } else {
        false
    };

    verify_unchanged_inputs(&mut outcomes, &watched_hashes)?;
    let evaluated_count = outcomes
        .iter()
        .filter(|o| o.status == CandidateEvalStatus::Evaluated)
        .count();
    let unsupported_count = outcomes
        .iter()
        .filter(|o| o.status == CandidateEvalStatus::Unsupported)
        .count();

    Ok(UnifiedEvalResult {
        schema: 1,
        manifest_format,
        manifest_sha256,
        ledger_recorded,
        input_files_unchanged: true,
        evaluated_count,
        unsupported_count,
        outcomes,
        reports,
    })
}

fn record_file_hash(map: &mut BTreeMap<PathBuf, String>, path: &Path) -> Result<()> {
    let (sha, _) = sha256_file(path)?;
    map.insert(path.to_path_buf(), sha);
    Ok(())
}

fn record_rel_hash(map: &mut BTreeMap<PathBuf, String>, base_dir: &Path, rel: &str) -> Result<()> {
    let abs = resolve_rel_path(base_dir, rel);
    if abs.is_file() {
        record_file_hash(map, &abs)?;
    }
    Ok(())
}

fn verify_unchanged_inputs(
    outcomes: &mut [EvaluatorCandidateOutcome],
    watched: &BTreeMap<PathBuf, String>,
) -> Result<()> {
    for (path, before) in watched {
        let (after, _) = sha256_file(path).with_context(|| {
            format!(
                "post-evaluation read-only check failed on {}",
                path.display()
            )
        })?;
        if &after != before {
            bail!(
                "evaluator read-only invariant violated: `{}` mutated (before={}, after={})",
                path.display(),
                before,
                after
            );
        }
    }
    for outcome in outcomes {
        outcome.input_files_unchanged = true;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn eval_any_frozen_model_artifact(
    cand: &FrozenCandidateSpec,
    manifest_sha256: &str,
    base_dir: &Path,
    calibrator: &Calibrator,
    artifact: FrozenModelArtifact,
    handle: &FinalEvalHandle,
    e5_encoder: Option<E5EncodeBatchFn<'_>>,
) -> Result<std::result::Result<FullFinalEvalReport, String>> {
    let report = match artifact {
        FrozenModelArtifact::SparseLinear {
            classifier,
            oos_threshold,
            ..
        } => {
            let items = handle.unlabeled_intent_inputs(&cand.dataset_id)?;
            let (preds, lats) =
                run_intent_classifier_eval(&items, calibrator, oos_threshold, |t| {
                    classifier.predict(t)
                });
            let meta = FinalEvalExecMeta {
                candidate_id: &cand.candidate_id,
                submission_manifest_sha256: manifest_sha256,
                latencies_us: &lats,
                artifact_disk_bytes: cand.artifact_bytes,
                weight_ram_bytes: classifier.weight_bytes(),
                encoder_calls: 0,
            };
            handle.score_intent_full(&cand.dataset_id, &preds, &meta)?
        }
        FrozenModelArtifact::CompressedSparse {
            classifier,
            oos_threshold,
            ..
        } => {
            let items = handle.unlabeled_intent_inputs(&cand.dataset_id)?;
            let ram = classifier.total_ram_bytes();
            let (preds, lats) =
                run_intent_classifier_eval(&items, calibrator, oos_threshold, |t| {
                    classifier.predict(t)
                });
            let meta = FinalEvalExecMeta {
                candidate_id: &cand.candidate_id,
                submission_manifest_sha256: manifest_sha256,
                latencies_us: &lats,
                artifact_disk_bytes: cand.artifact_bytes,
                weight_ram_bytes: ram,
                encoder_calls: 0,
            };
            handle.score_intent_full(&cand.dataset_id, &preds, &meta)?
        }
        FrozenModelArtifact::CompressedBinaryRef {
            binary_path,
            binary_sha256,
            oos_threshold,
            ..
        } => {
            let bin_abs = verify_safe_rel_and_digest(
                base_dir,
                &binary_path,
                &binary_sha256,
                &cand.candidate_id,
                "compressed binary",
            )?;
            let bin_size = std::fs::metadata(&bin_abs)?.len();
            let classifier =
                CompressedSparseClassifier::from_binary_bytes(&std::fs::read(&bin_abs)?)?;
            let ram = classifier.total_ram_bytes();
            let items = handle.unlabeled_intent_inputs(&cand.dataset_id)?;
            let (preds, lats) =
                run_intent_classifier_eval(&items, calibrator, oos_threshold, |t| {
                    classifier.predict(t)
                });
            let meta = FinalEvalExecMeta {
                candidate_id: &cand.candidate_id,
                submission_manifest_sha256: manifest_sha256,
                latencies_us: &lats,
                artifact_disk_bytes: bin_size,
                weight_ram_bytes: ram,
                encoder_calls: 0,
            };
            handle.score_intent_full(&cand.dataset_id, &preds, &meta)?
        }
        FrozenModelArtifact::OpenWorldLayeredSparse {
            classifier,
            centroids,
            ovr_bank,
            gate,
            revoked_intents,
            known_intents,
            ..
        } => {
            let items = handle.unlabeled_intent_inputs(&cand.dataset_id)?;
            let mut preds = Vec::with_capacity(items.len());
            let mut lats = Vec::with_capacity(items.len());
            for item in &items {
                let t0 = Instant::now();
                let sig = extract_open_world_signals(
                    &classifier,
                    &centroids,
                    ovr_bank.as_ref(),
                    &revoked_intents,
                    &item.text,
                );
                let (accepted, _) = accept_layered(&sig, &gate);
                lats.push(t0.elapsed().as_micros());
                let cal_p = calibrator.apply(sig.p_top_with_bg);
                preds.push(IntentFinalPrediction {
                    id: item.id.clone(),
                    predicted_label: accepted.then(|| sig.predicted_intent.clone()),
                    raw_top_prob: sig.p_top_with_bg,
                    calibrated_top_prob: cal_p,
                    probs: BTreeMap::new(),
                    abstained: !accepted,
                });
            }
            let meta = FinalEvalExecMeta {
                candidate_id: &cand.candidate_id,
                submission_manifest_sha256: manifest_sha256,
                latencies_us: &lats,
                artifact_disk_bytes: cand.artifact_bytes,
                weight_ram_bytes: classifier.weight_bytes(),
                encoder_calls: 0,
            };
            handle.score_intent_full_with_scope(
                &cand.dataset_id,
                &preds,
                known_intents.as_ref(),
                &meta,
            )?
        }
        FrozenModelArtifact::IndexedSkillBank {
            bank,
            known_intents,
            ..
        } => {
            let items = handle.unlabeled_intent_inputs(&cand.dataset_id)?;
            let mut preds = Vec::with_capacity(items.len());
            let mut lats = Vec::with_capacity(items.len());
            for item in &items {
                let t0 = Instant::now();
                let dec = bank.evaluate(&item.text);
                lats.push(t0.elapsed().as_micros());
                let cal_p = calibrator.apply(dec.prob_with_bg);
                preds.push(IntentFinalPrediction {
                    id: item.id.clone(),
                    predicted_label: if dec.matched { dec.intent } else { None },
                    raw_top_prob: dec.prob_with_bg,
                    calibrated_top_prob: cal_p,
                    probs: BTreeMap::new(),
                    abstained: !dec.matched,
                });
            }
            let meta = FinalEvalExecMeta {
                candidate_id: &cand.candidate_id,
                submission_manifest_sha256: manifest_sha256,
                latencies_us: &lats,
                artifact_disk_bytes: cand.artifact_bytes,
                weight_ram_bytes: bank.total_ram_bytes(),
                encoder_calls: 0,
            };
            handle.score_intent_full_with_scope(
                &cand.dataset_id,
                &preds,
                known_intents.as_ref(),
                &meta,
            )?
        }
        FrozenModelArtifact::DenseE5Linear {
            classifier,
            model_id,
            model_manifest_sha256,
            oos_threshold,
            ..
        } => {
            let Some(encode) = e5_encoder else {
                return Ok(Err(format!(
                    "candidate `{}` requires E5 encoder `{model_id}` for final evaluation",
                    cand.candidate_id
                )));
            };
            let items = handle.unlabeled_intent_inputs(&cand.dataset_id)?;
            let texts: Vec<String> = items.iter().map(|i| i.text.clone()).collect();
            let t_enc = Instant::now();
            let vecs = encode(&texts, &model_id, &model_manifest_sha256)?;
            let enc_total_us = t_enc.elapsed().as_micros();
            let per_enc_us = enc_total_us / items.len().max(1) as u128;

            let mut preds = Vec::with_capacity(items.len());
            let mut lats = Vec::with_capacity(items.len());
            for (item, emb) in items.iter().zip(vecs.iter()) {
                let t0 = Instant::now();
                let p = classifier.predict(emb);
                lats.push(per_enc_us + t0.elapsed().as_micros());
                let cal_p = calibrator.apply(p.confidence);
                let abstained = oos_threshold.is_some_and(|thr| cal_p < thr);
                preds.push(IntentFinalPrediction {
                    id: item.id.clone(),
                    predicted_label: if abstained { None } else { Some(p.label) },
                    raw_top_prob: p.confidence,
                    calibrated_top_prob: cal_p,
                    probs: p.probabilities,
                    abstained,
                });
            }
            let meta = FinalEvalExecMeta {
                candidate_id: &cand.candidate_id,
                submission_manifest_sha256: manifest_sha256,
                latencies_us: &lats,
                artifact_disk_bytes: cand.artifact_bytes,
                weight_ram_bytes: classifier.weight_bytes(),
                encoder_calls: items.len(),
            };
            handle.score_intent_full(&cand.dataset_id, &preds, &meta)?
        }
        FrozenModelArtifact::NoulBinarySparse {
            classifier, cutoff, ..
        } => {
            let items = handle.unlabeled_assin2_inputs()?;
            let mut preds = Vec::with_capacity(items.len());
            let mut lats = Vec::with_capacity(items.len());
            for item in &items {
                let t0 = Instant::now();
                let (py, _) = classifier.predict_proba(&item.premise, &item.hypothesis, None);
                lats.push(t0.elapsed().as_micros());
                let pred_ent = if py >= cutoff {
                    Assin2Entailment::Entailment
                } else {
                    Assin2Entailment::None
                };
                let raw_conf = py.max(1.0 - py);
                let cal_conf = calibrator.apply(raw_conf);
                preds.push(Assin2FinalPrediction {
                    id: item.id.clone(),
                    predicted: Some(pred_ent),
                    affirmative_prob: py,
                    top_confidence: cal_conf,
                    abstained: false,
                });
            }
            let meta = FinalEvalExecMeta {
                candidate_id: &cand.candidate_id,
                submission_manifest_sha256: manifest_sha256,
                latencies_us: &lats,
                artifact_disk_bytes: cand.artifact_bytes,
                weight_ram_bytes: classifier.classifier.weight_bytes(),
                encoder_calls: 0,
            };
            handle.score_assin2_full(&preds, &meta)?
        }
        FrozenModelArtifact::OrdinalScore {
            scale_min,
            predictor,
            ..
        } => {
            let items = handle.unlabeled_assin2_inputs()?;
            let mut preds = Vec::with_capacity(items.len());
            let mut lats = Vec::with_capacity(items.len());
            for item in &items {
                let paired = format_assin2_ordinal_pair(&item.premise, &item.hypothesis);
                let t0 = Instant::now();
                let op = predictor.predict(&paired);
                lats.push(t0.elapsed().as_micros());
                let cal_conf = calibrator.apply(op.confidence);
                preds.push(OrdinalFinalPrediction {
                    id: item.id.clone(),
                    expected_score: op.expected_score,
                    predicted_level: op.predicted_level,
                    top_confidence: cal_conf,
                    abstained: false,
                });
            }
            let ram = predictor
                .cumulative_heads
                .iter()
                .map(|c| c.weight_bytes())
                .sum();
            let meta = FinalEvalExecMeta {
                candidate_id: &cand.candidate_id,
                submission_manifest_sha256: manifest_sha256,
                latencies_us: &lats,
                artifact_disk_bytes: cand.artifact_bytes,
                weight_ram_bytes: ram,
                encoder_calls: 0,
            };
            handle.score_assin2_ordinal_full(&preds, scale_min, &meta)?
        }
        other => {
            return eval_v8_frozen_variant(
                &cand.candidate_id,
                manifest_sha256,
                base_dir,
                cand.artifact_bytes,
                calibrator,
                other,
                handle,
            );
        }
    };
    Ok(Ok(report))
}

fn eval_v8_frozen_variant(
    candidate_id: &str,
    manifest_sha256: &str,
    base_dir: &Path,
    artifact_bytes: u64,
    calibrator: &Calibrator,
    variant: FrozenModelArtifact,
    handle: &FinalEvalHandle,
) -> Result<std::result::Result<FullFinalEvalReport, String>> {
    match variant {
        FrozenModelArtifact::CompressedSparseV2Ref {
            dataset_id,
            binary_path,
            binary_sha256,
            oos_threshold,
        } => {
            let bin_abs = verify_safe_rel_and_digest(
                base_dir,
                &binary_path,
                &binary_sha256,
                candidate_id,
                "ALRCS2 binary",
            )?;
            let bin_size = std::fs::metadata(&bin_abs)?.len();
            let clf = CompressedSparseV2::from_binary_bytes(&std::fs::read(&bin_abs)?)?;
            let items = handle.unlabeled_intent_inputs(&dataset_id)?;
            let (preds, lats) =
                run_intent_classifier_eval(&items, calibrator, oos_threshold, |t| clf.predict(t));
            let meta = FinalEvalExecMeta {
                candidate_id,
                submission_manifest_sha256: manifest_sha256,
                latencies_us: &lats,
                artifact_disk_bytes: bin_size,
                weight_ram_bytes: clf.memory_breakdown(bin_size as usize).total_ram_bytes,
                encoder_calls: 0,
            };
            Ok(Ok(handle.score_intent_full(&dataset_id, &preds, &meta)?))
        }
        FrozenModelArtifact::KnowledgeArtifactRef {
            dataset_id,
            artifact_path,
            artifact_sha256,
            verifier_path,
            verifier_sha256,
            known_intents,
            prefer_base_only,
        } => {
            let art_abs = verify_safe_rel_and_digest(
                base_dir,
                &artifact_path,
                &artifact_sha256,
                candidate_id,
                "ALRKA1 artifact",
            )?;
            let disk_bytes = std::fs::metadata(&art_abs)?.len();
            let mut art = KnowledgeArtifact::from_bytes(&std::fs::read(&art_abs)?)?;
            if let (Some(vp), Some(vsha)) = (verifier_path, verifier_sha256) {
                let v_abs = verify_safe_rel_and_digest(
                    base_dir,
                    &vp,
                    &vsha,
                    candidate_id,
                    "ALRKV1 verifier",
                )?;
                art.semantic_verifier = Some(CompactVerifier::from_bytes(&std::fs::read(&v_abs)?)?);
            }
            let items = handle.unlabeled_intent_inputs(&dataset_id)?;
            let mut preds = Vec::with_capacity(items.len());
            let mut lats = Vec::with_capacity(items.len());
            for item in &items {
                let t0 = Instant::now();
                let dec = if prefer_base_only {
                    art.decide_base(&item.text)
                } else {
                    art.decide(&item.text)
                };
                lats.push(t0.elapsed().as_micros());
                preds.push(artifact_decision_to_pred(&item.id, dec, Some(calibrator)));
            }
            let meta = FinalEvalExecMeta {
                candidate_id,
                submission_manifest_sha256: manifest_sha256,
                latencies_us: &lats,
                artifact_disk_bytes: disk_bytes,
                weight_ram_bytes: art.weight_ram_bytes(),
                encoder_calls: 0,
            };
            Ok(Ok(handle.score_intent_full_with_scope(
                &dataset_id,
                &preds,
                known_intents.as_ref(),
                &meta,
            )?))
        }
        FrozenModelArtifact::CompiledDomainIndexSpec {
            dataset_id,
            domain,
            skills_path,
            skills_sha256,
            min_margin,
            known_intents,
        } => {
            let sk_abs = verify_safe_rel_and_digest(
                base_dir,
                &skills_path,
                &skills_sha256,
                candidate_id,
                "compiled skills JSON",
            )?;
            let disk_bytes = std::fs::metadata(&sk_abs)?.len();
            let skills: Vec<CompiledSkill> = serde_json::from_slice(&std::fs::read(&sk_abs)?)?;
            let index =
                CompiledDomainIndex::build_with_retrieval(&domain, &skills, RetrievalMode::Auto);
            let items = handle.unlabeled_intent_inputs(&dataset_id)?;
            let mut preds = Vec::with_capacity(items.len());
            let mut lats = Vec::with_capacity(items.len());
            for item in &items {
                let t0 = Instant::now();
                let dec = index.evaluate(&item.text, min_margin, None, RiskClass::Informational);
                lats.push(t0.elapsed().as_micros());
                let raw_conf = (((dec.positive_score - dec.negative_score).tanh()) * 0.5 + 0.5)
                    .clamp(0.0, 1.0);
                let cal_conf = calibrator.apply(raw_conf);
                let accepted = dec.matched && !dec.abstained;
                preds.push(IntentFinalPrediction {
                    id: item.id.clone(),
                    predicted_label: if accepted { dec.intent } else { None },
                    raw_top_prob: raw_conf,
                    calibrated_top_prob: cal_conf,
                    probs: BTreeMap::new(),
                    abstained: !accepted,
                });
            }
            let meta = FinalEvalExecMeta {
                candidate_id,
                submission_manifest_sha256: manifest_sha256,
                latencies_us: &lats,
                artifact_disk_bytes: disk_bytes,
                weight_ram_bytes: index.total_ram_bytes(),
                encoder_calls: 0,
            };
            Ok(Ok(handle.score_intent_full_with_scope(
                &dataset_id,
                &preds,
                known_intents.as_ref(),
                &meta,
            )?))
        }
        FrozenModelArtifact::DynamicChoiceSpec {
            dataset_id,
            default_candidates,
            verifier_path,
            verifier_sha256,
            options,
        } => eval_choice_spec_variant(
            candidate_id,
            &dataset_id,
            manifest_sha256,
            artifact_bytes,
            base_dir,
            handle,
            calibrator,
            &default_candidates,
            verifier_path.as_deref(),
            verifier_sha256.as_deref(),
            None,
            &options,
        ),
        FrozenModelArtifact::SemanticChoiceSpec {
            dataset_id,
            default_candidates,
            representation_path,
            representation_sha256,
            verifier_path,
            verifier_sha256,
            options,
        } => {
            let r_abs = verify_safe_rel_and_digest(
                base_dir,
                &representation_path,
                &representation_sha256,
                candidate_id,
                "ALRSR1 semantic representation",
            )?;
            let repr = load_semantic_repr_file(&r_abs)?;
            eval_choice_spec_variant(
                candidate_id,
                &dataset_id,
                manifest_sha256,
                artifact_bytes,
                base_dir,
                handle,
                calibrator,
                &default_candidates,
                verifier_path.as_deref(),
                verifier_sha256.as_deref(),
                Some(&repr),
                &options,
            )
        }
        FrozenModelArtifact::DynamicScoreSpec { dataset_id, rubric } => {
            if dataset_id == "assin2" {
                let items = handle.unlabeled_assin2_inputs()?;
                let mut preds = Vec::with_capacity(items.len());
                let mut lats = Vec::with_capacity(items.len());
                for item in &items {
                    let paired = format_assin2_ordinal_pair(&item.premise, &item.hypothesis);
                    let t0 = Instant::now();
                    let out = dynamic_score::score(&paired, &rubric);
                    lats.push(t0.elapsed().as_micros());
                    preds.push(OrdinalFinalPrediction {
                        id: item.id.clone(),
                        expected_score: out.score - rubric.min,
                        predicted_level: out.level,
                        top_confidence: calibrator.apply(out.confidence),
                        abstained: out.abstained,
                    });
                }
                let meta = FinalEvalExecMeta {
                    candidate_id,
                    submission_manifest_sha256: manifest_sha256,
                    latencies_us: &lats,
                    artifact_disk_bytes: artifact_bytes,
                    weight_ram_bytes: 0,
                    encoder_calls: 0,
                };
                Ok(Ok(
                    handle.score_assin2_ordinal_full(&preds, rubric.min, &meta)?
                ))
            } else {
                let items: Vec<UnlabeledEvalItem> =
                    handle.unlabeled_ordinal_text_inputs(&dataset_id)?;
                let mut preds = Vec::with_capacity(items.len());
                let mut lats = Vec::with_capacity(items.len());
                for item in &items {
                    let t0 = Instant::now();
                    let out = dynamic_score::score(&item.text, &rubric);
                    lats.push(t0.elapsed().as_micros());
                    preds.push(OrdinalFinalPrediction {
                        id: item.id.clone(),
                        expected_score: out.score - rubric.min,
                        predicted_level: out.level,
                        top_confidence: calibrator.apply(out.confidence),
                        abstained: out.abstained,
                    });
                }
                let meta = FinalEvalExecMeta {
                    candidate_id,
                    submission_manifest_sha256: manifest_sha256,
                    latencies_us: &lats,
                    artifact_disk_bytes: artifact_bytes,
                    weight_ram_bytes: 0,
                    encoder_calls: 0,
                };
                Ok(Ok(handle.score_ordinal_text_full(
                    &dataset_id,
                    &preds,
                    rubric.min,
                    &meta,
                )?))
            }
        }
        FrozenModelArtifact::SemanticScoreSpec {
            dataset_id,
            rubric,
            representation_path,
            representation_sha256,
        } => {
            let r_abs = verify_safe_rel_and_digest(
                base_dir,
                &representation_path,
                &representation_sha256,
                candidate_id,
                "ALRSR1 semantic representation",
            )?;
            let repr = load_semantic_repr_file(&r_abs)?;
            if repr.spec.v94.is_none() && repr.spec.v95.is_none() {
                bail!("SemanticScoreSpec requires `spec.v94` or `spec.v95` inside loaded ALRSR1 representation");
            }
            let weight_ram = repr.weight_ram_bytes();
            if dataset_id == "assin2" {
                let items = handle.unlabeled_assin2_inputs()?;
                let mut preds = Vec::with_capacity(items.len());
                let mut lats = Vec::with_capacity(items.len());
                for item in &items {
                    let t0 = Instant::now();
                    let out = if repr.spec.v95.is_some() {
                        crate::semantic_v95::evaluate_score_v95_sts_pair(
                            &repr,
                            &item.premise,
                            &item.hypothesis,
                            &rubric,
                        )
                    } else {
                        crate::semantic_v94::evaluate_score_v94_sts_pair(
                            &repr,
                            &item.premise,
                            &item.hypothesis,
                            &rubric,
                        )
                    };
                    lats.push(t0.elapsed().as_micros());
                    preds.push(OrdinalFinalPrediction {
                        id: item.id.clone(),
                        expected_score: out.score - rubric.min,
                        predicted_level: out.level,
                        top_confidence: calibrator.apply(out.confidence),
                        abstained: out.abstained,
                    });
                }
                let meta = FinalEvalExecMeta {
                    candidate_id,
                    submission_manifest_sha256: manifest_sha256,
                    latencies_us: &lats,
                    artifact_disk_bytes: artifact_bytes,
                    weight_ram_bytes: weight_ram,
                    encoder_calls: 0,
                };
                Ok(Ok(
                    handle.score_assin2_ordinal_full(&preds, rubric.min, &meta)?
                ))
            } else {
                let items: Vec<UnlabeledEvalItem> =
                    handle.unlabeled_ordinal_text_inputs(&dataset_id)?;
                let mut preds = Vec::with_capacity(items.len());
                let mut lats = Vec::with_capacity(items.len());
                for item in &items {
                    let t0 = Instant::now();
                    let out = if repr.spec.v95.is_some() {
                        crate::semantic_v95::evaluate_score_v95(&repr, &item.text, &rubric)
                    } else {
                        crate::semantic_v94::evaluate_score_v94(&repr, &item.text, &rubric)
                    };
                    lats.push(t0.elapsed().as_micros());
                    preds.push(OrdinalFinalPrediction {
                        id: item.id.clone(),
                        expected_score: out.score - rubric.min,
                        predicted_level: out.level,
                        top_confidence: calibrator.apply(out.confidence),
                        abstained: out.abstained,
                    });
                }
                let meta = FinalEvalExecMeta {
                    candidate_id,
                    submission_manifest_sha256: manifest_sha256,
                    latencies_us: &lats,
                    artifact_disk_bytes: artifact_bytes,
                    weight_ram_bytes: weight_ram,
                    encoder_calls: 0,
                };
                Ok(Ok(handle.score_ordinal_text_full(
                    &dataset_id,
                    &preds,
                    rubric.min,
                    &meta,
                )?))
            }
        }
        FrozenModelArtifact::NoulFourStateEvidence { dataset_id } => eval_noul_spec_variant(
            candidate_id,
            &dataset_id,
            manifest_sha256,
            artifact_bytes,
            handle,
            calibrator,
            None,
        ),
        FrozenModelArtifact::SemanticNoulSpec {
            dataset_id,
            representation_path,
            representation_sha256,
        } => {
            let r_abs = verify_safe_rel_and_digest(
                base_dir,
                &representation_path,
                &representation_sha256,
                candidate_id,
                "ALRSR1 semantic representation",
            )?;
            let repr = load_semantic_repr_file(&r_abs)?;
            eval_noul_spec_variant(
                candidate_id,
                &dataset_id,
                manifest_sha256,
                artifact_bytes,
                handle,
                calibrator,
                Some(&repr),
            )
        }
        FrozenModelArtifact::PredicateExprSpec { dataset_id, expr } => {
            let items = handle.unlabeled_intent_inputs(&dataset_id)?;
            let mut preds = Vec::with_capacity(items.len());
            let mut lats = Vec::with_capacity(items.len());
            for item in &items {
                let t0 = Instant::now();
                let out = evaluate_predicate(&expr, &item.text);
                lats.push(t0.elapsed().as_micros());
                let (lbl, abstained) = match out.decision {
                    PredicateDecision::True => (Some("true".to_string()), false),
                    PredicateDecision::False => (Some("false".to_string()), false),
                    PredicateDecision::Abstain => (None, true),
                };
                let raw_p = (out.p_true.max(1.0 - out.p_true)) as f64;
                preds.push(IntentFinalPrediction {
                    id: item.id.clone(),
                    predicted_label: lbl,
                    raw_top_prob: raw_p,
                    calibrated_top_prob: calibrator.apply(raw_p),
                    probs: BTreeMap::new(),
                    abstained,
                });
            }
            let meta = FinalEvalExecMeta {
                candidate_id,
                submission_manifest_sha256: manifest_sha256,
                latencies_us: &lats,
                artifact_disk_bytes: artifact_bytes,
                weight_ram_bytes: 0,
                encoder_calls: 0,
            };
            Ok(Ok(handle.score_intent_full(&dataset_id, &preds, &meta)?))
        }
        FrozenModelArtifact::CascadeRuntimeBundle {
            dataset_id,
            skills_path,
            skills_sha256,
            min_margin,
            artifact_path,
            artifact_sha256,
            verifier_path,
            verifier_sha256,
            known_intents,
        } => {
            let art_abs = verify_safe_rel_and_digest(
                base_dir,
                &artifact_path,
                &artifact_sha256,
                candidate_id,
                "cascade ALRKA1 artifact",
            )?;
            let mut disk_bytes = std::fs::metadata(&art_abs)?.len();
            let mut art = KnowledgeArtifact::from_bytes(&std::fs::read(&art_abs)?)?;
            if let (Some(vp), Some(vsha)) = (verifier_path, verifier_sha256) {
                let v_abs = verify_safe_rel_and_digest(
                    base_dir,
                    &vp,
                    &vsha,
                    candidate_id,
                    "cascade ALRKV1 verifier",
                )?;
                disk_bytes += std::fs::metadata(&v_abs)?.len();
                art.semantic_verifier = Some(CompactVerifier::from_bytes(&std::fs::read(&v_abs)?)?);
            }
            let skills_index = if let (Some(sp), Some(ssha)) = (skills_path, skills_sha256) {
                let sk_abs = verify_safe_rel_and_digest(
                    base_dir,
                    &sp,
                    &ssha,
                    candidate_id,
                    "cascade compiled skills",
                )?;
                disk_bytes += std::fs::metadata(&sk_abs)?.len();
                let skills: Vec<CompiledSkill> = serde_json::from_slice(&std::fs::read(&sk_abs)?)?;
                Some(CompiledDomainIndex::build_with_retrieval(
                    &dataset_id,
                    &skills,
                    RetrievalMode::Auto,
                ))
            } else {
                None
            };
            let margin_thr = min_margin.unwrap_or(0.05);
            let items = handle.unlabeled_intent_inputs(&dataset_id)?;
            let mut preds = Vec::with_capacity(items.len());
            let mut lats = Vec::with_capacity(items.len());
            for item in &items {
                let t0 = Instant::now();
                let pred = if let Some(idx) = &skills_index {
                    let sdec = idx.evaluate(&item.text, margin_thr, None, RiskClass::Informational);
                    if sdec.matched && !sdec.abstained {
                        let raw_p = (((sdec.positive_score - sdec.negative_score).tanh()) * 0.5
                            + 0.5)
                            .clamp(0.0, 1.0);
                        Some(IntentFinalPrediction {
                            id: item.id.clone(),
                            predicted_label: sdec.intent,
                            raw_top_prob: raw_p,
                            calibrated_top_prob: calibrator.apply(raw_p),
                            probs: BTreeMap::new(),
                            abstained: false,
                        })
                    } else {
                        None
                    }
                } else {
                    None
                };
                let final_pred = match pred {
                    Some(p) => p,
                    None => {
                        let adec = art.decide(&item.text);
                        artifact_decision_to_pred(&item.id, adec, Some(calibrator))
                    }
                };
                lats.push(t0.elapsed().as_micros());
                preds.push(final_pred);
            }
            let ram = art.weight_ram_bytes()
                + skills_index
                    .as_ref()
                    .map(|idx| idx.total_ram_bytes())
                    .unwrap_or(0);
            let meta = FinalEvalExecMeta {
                candidate_id,
                submission_manifest_sha256: manifest_sha256,
                latencies_us: &lats,
                artifact_disk_bytes: disk_bytes,
                weight_ram_bytes: ram,
                encoder_calls: 0,
            };
            Ok(Ok(handle.score_intent_full_with_scope(
                &dataset_id,
                &preds,
                known_intents.as_ref(),
                &meta,
            )?))
        }
        FrozenModelArtifact::UnsupportedArtifact {
            artifact_kind,
            reason,
            ..
        } => Ok(Err(format!(
            "artifact kind `{artifact_kind}` is unsupported: {reason}"
        ))),
        _ => Ok(Err(
            "unexpected artifact variant reached eval_v8_frozen_variant".to_string(),
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_choice_spec_variant(
    candidate_id: &str,
    dataset_id: &str,
    manifest_sha256: &str,
    artifact_bytes: u64,
    base_dir: &Path,
    handle: &FinalEvalHandle,
    calibrator: &Calibrator,
    default_candidates: &[DynamicCandidate],
    verifier_path: Option<&str>,
    verifier_sha256: Option<&str>,
    semantic_repr: Option<&SemanticCompilerModel>,
    options: &DynamicChoiceOptions,
) -> Result<std::result::Result<FullFinalEvalReport, String>> {
    let verifier = if let (Some(vp), Some(vsha)) = (verifier_path, verifier_sha256) {
        let v_abs =
            verify_safe_rel_and_digest(base_dir, vp, vsha, candidate_id, "ALRKV1 verifier")?;
        Some(CompactVerifier::from_bytes(&std::fs::read(&v_abs)?)?)
    } else {
        None
    };

    let dyn_items: Vec<(String, String, Option<Vec<DynamicCandidate>>)> =
        match handle.unlabeled_dynamic_choice_inputs(dataset_id) {
            Ok(items) => items
                .into_iter()
                .map(|it| (it.id, it.text, it.candidates))
                .collect(),
            Err(_) if !default_candidates.is_empty() => handle
                .unlabeled_intent_inputs(dataset_id)?
                .into_iter()
                .map(|it| (it.id, it.text, None))
                .collect(),
            Err(err) => return Err(err),
        };

    let mut preds = Vec::with_capacity(dyn_items.len());
    let mut lats = Vec::with_capacity(dyn_items.len());
    for (id, text, item_cands) in &dyn_items {
        let cands = item_cands.as_deref().unwrap_or(default_candidates);
        let t0 = Instant::now();
        let out = dynamic_choice::decide_with_representation(
            text,
            cands,
            verifier.as_ref(),
            semantic_repr,
            options,
        );
        lats.push(t0.elapsed().as_micros());
        let cal_p = calibrator.apply(out.confidence);
        preds.push(IntentFinalPrediction {
            id: id.clone(),
            predicted_label: if out.abstained {
                None
            } else {
                out.choice.clone()
            },
            raw_top_prob: out.confidence,
            calibrated_top_prob: cal_p,
            probs: out.probabilities(),
            abstained: out.abstained,
        });
    }
    let vram = verifier
        .as_ref()
        .and_then(|v| v.to_section_bytes().ok())
        .map(|b| b.len())
        .unwrap_or(0);
    let sem_ram = semantic_repr.map(|r| r.weight_ram_bytes()).unwrap_or(0);
    let meta = FinalEvalExecMeta {
        candidate_id,
        submission_manifest_sha256: manifest_sha256,
        latencies_us: &lats,
        artifact_disk_bytes: artifact_bytes,
        weight_ram_bytes: vram + sem_ram,
        encoder_calls: 0,
    };
    Ok(Ok(handle.score_intent_full(dataset_id, &preds, &meta)?))
}

#[allow(clippy::too_many_arguments)]
fn eval_binary_candidate_bytes(
    candidate_id: &str,
    dataset_id: &str,
    manifest_sha256: &str,
    bytes: &[u8],
    disk_bytes: u64,
    verifier: Option<CompactVerifier>,
    calibrator: Option<&Calibrator>,
    known_intents: Option<&BTreeSet<String>>,
    oos_threshold: Option<f64>,
    handle: &FinalEvalHandle,
) -> Result<std::result::Result<FullFinalEvalReport, String>> {
    let default_cal = Calibrator::Identity;
    let cal = calibrator.unwrap_or(&default_cal);

    if bytes.starts_with(b"ALRKA1\0\0") {
        let mut art = match KnowledgeArtifact::from_bytes(bytes) {
            Ok(a) => a,
            Err(err) => return Ok(Err(format!("unsupported ALRKA1 binary: {err}"))),
        };
        if let Some(v) = verifier {
            art.semantic_verifier = Some(v);
        }
        let apply_external_cal =
            calibrator.filter(|_| !art.capabilities.contains(&Capability::Calibrated));
        let items = handle.unlabeled_intent_inputs(dataset_id)?;
        let mut preds = Vec::with_capacity(items.len());
        let mut lats = Vec::with_capacity(items.len());
        for item in &items {
            let t0 = Instant::now();
            let dec = art.decide(&item.text);
            lats.push(t0.elapsed().as_micros());
            preds.push(artifact_decision_to_pred(&item.id, dec, apply_external_cal));
        }
        let meta = FinalEvalExecMeta {
            candidate_id,
            submission_manifest_sha256: manifest_sha256,
            latencies_us: &lats,
            artifact_disk_bytes: disk_bytes,
            weight_ram_bytes: art.weight_ram_bytes(),
            encoder_calls: 0,
        };
        return Ok(Ok(handle.score_intent_full_with_scope(
            dataset_id,
            &preds,
            known_intents,
            &meta,
        )?));
    }

    if bytes.starts_with(b"ALRCS1\0\0") {
        let clf = match CompressedSparseClassifier::from_binary_bytes(bytes) {
            Ok(c) => c,
            Err(err) => return Ok(Err(format!("unsupported ALRCS1 binary: {err}"))),
        };
        let items = handle.unlabeled_intent_inputs(dataset_id)?;
        let (preds, lats) =
            run_intent_classifier_eval(&items, cal, oos_threshold, |t| clf.predict(t));
        let meta = FinalEvalExecMeta {
            candidate_id,
            submission_manifest_sha256: manifest_sha256,
            latencies_us: &lats,
            artifact_disk_bytes: disk_bytes,
            weight_ram_bytes: clf.total_ram_bytes(),
            encoder_calls: 0,
        };
        return Ok(Ok(handle.score_intent_full(dataset_id, &preds, &meta)?));
    }

    if bytes.starts_with(b"ALRCS2\0\0") {
        let clf = match CompressedSparseV2::from_binary_bytes(bytes) {
            Ok(c) => c,
            Err(err) => return Ok(Err(format!("unsupported ALRCS2 binary: {err}"))),
        };
        let items = handle.unlabeled_intent_inputs(dataset_id)?;
        let (preds, lats) =
            run_intent_classifier_eval(&items, cal, oos_threshold, |t| clf.predict(t));
        let meta = FinalEvalExecMeta {
            candidate_id,
            submission_manifest_sha256: manifest_sha256,
            latencies_us: &lats,
            artifact_disk_bytes: disk_bytes,
            weight_ram_bytes: clf.memory_breakdown(disk_bytes as usize).total_ram_bytes,
            encoder_calls: 0,
        };
        return Ok(Ok(handle.score_intent_full(dataset_id, &preds, &meta)?));
    }

    if bytes.starts_with(b"ALRKV1\0\0") {
        let ver = match CompactVerifier::from_bytes(bytes) {
            Ok(v) => v,
            Err(err) => return Ok(Err(format!("unsupported ALRKV1 binary: {err}"))),
        };
        if dataset_id != "assin2" {
            return Ok(Err(format!(
                "standalone ALRKV1 verifier only evaluates pairwise datasets (`assin2`), got `{dataset_id}`"
            )));
        }
        let items = handle.unlabeled_assin2_inputs()?;
        let mut preds = Vec::with_capacity(items.len());
        let mut lats = Vec::with_capacity(items.len());
        for item in &items {
            let t0 = Instant::now();
            let det = ver.score_detail(&item.premise, &item.hypothesis);
            lats.push(t0.elapsed().as_micros());
            let ent = if det.score >= ver.spec.accept_threshold {
                Assin2Entailment::Entailment
            } else {
                Assin2Entailment::None
            };
            let conf = cal.apply(det.score.max(1.0 - det.score));
            preds.push(Assin2FinalPrediction {
                id: item.id.clone(),
                predicted: Some(ent),
                affirmative_prob: det.score,
                top_confidence: conf,
                abstained: false,
            });
        }
        let ram = ver.to_section_bytes().map(|b| b.len()).unwrap_or(0);
        let meta = FinalEvalExecMeta {
            candidate_id,
            submission_manifest_sha256: manifest_sha256,
            latencies_us: &lats,
            artifact_disk_bytes: disk_bytes,
            weight_ram_bytes: ram,
            encoder_calls: 0,
        };
        return Ok(Ok(handle.score_assin2_full(&preds, &meta)?));
    }

    Ok(Err(
        "unrecognized binary artifact header; reported as Unsupported".to_string(),
    ))
}

fn eval_noul_spec_variant(
    candidate_id: &str,
    dataset_id: &str,
    manifest_sha256: &str,
    artifact_bytes: u64,
    handle: &FinalEvalHandle,
    calibrator: &Calibrator,
    semantic_repr: Option<&SemanticCompilerModel>,
) -> Result<std::result::Result<FullFinalEvalReport, String>> {
    let weight_ram_bytes = semantic_repr.map(|r| r.weight_ram_bytes()).unwrap_or(0);
    if let Ok(items) = handle.unlabeled_noul_4state_inputs(dataset_id) {
        let mut preds = Vec::with_capacity(items.len());
        let mut lats = Vec::with_capacity(items.len());
        for item in &items {
            let t0 = Instant::now();
            let (st, p_true, conf) = if let Some(repr) = semantic_repr {
                let out = if repr.spec.v95.is_some() {
                    crate::semantic_v95::evaluate_noul_v95(&item.state, &item.proposition, repr)
                } else {
                    crate::noul_v93::evaluate_noul_v93(
                        &item.state,
                        &item.proposition,
                        Some(repr),
                        None,
                    )
                };
                lats.push(t0.elapsed().as_micros());
                (
                    out.state,
                    out.relation_probs[0],
                    calibrator.apply(out.confidence),
                )
            } else {
                let ev = noul_evidence::assess(&item.state, &item.proposition);
                lats.push(t0.elapsed().as_micros());
                let (ev_state, pt, _) = ev.outcome();
                let st = match ev_state {
                    "affirmative" => NoulDecisionState::True,
                    "negative" => NoulDecisionState::False,
                    "conflicting" => NoulDecisionState::ConflictingEvidence,
                    _ => NoulDecisionState::Unknown,
                };
                (st, pt as f64, calibrator.apply((pt.max(1.0 - pt)) as f64))
            };
            preds.push(Noul4StatePrediction {
                id: item.id.clone(),
                predicted_state: st,
                p_true,
                confidence: conf,
            });
        }
        let meta = FinalEvalExecMeta {
            candidate_id,
            submission_manifest_sha256: manifest_sha256,
            latencies_us: &lats,
            artifact_disk_bytes: artifact_bytes,
            weight_ram_bytes,
            encoder_calls: 0,
        };
        Ok(Ok(handle.score_noul_4state_full(dataset_id, &preds, &meta)?))
    } else if dataset_id == "assin2" {
        let items = handle.unlabeled_assin2_inputs()?;
        let mut preds = Vec::with_capacity(items.len());
        let mut lats = Vec::with_capacity(items.len());
        for item in &items {
            let t0 = Instant::now();
            let (predicted, abstained, p_true, conf) = if let Some(repr) = semantic_repr {
                let out = if repr.spec.v95.is_some() {
                    crate::semantic_v95::evaluate_noul_v95(&item.premise, &item.hypothesis, repr)
                } else {
                    crate::noul_v93::evaluate_noul_v93(
                        &item.premise,
                        &item.hypothesis,
                        Some(repr),
                        None,
                    )
                };
                lats.push(t0.elapsed().as_micros());
                let (pred, abs) = match out.state {
                    NoulDecisionState::True => (Some(Assin2Entailment::Entailment), false),
                    NoulDecisionState::False | NoulDecisionState::ConflictingEvidence => {
                        (Some(Assin2Entailment::None), false)
                    }
                    NoulDecisionState::Unknown => (None, true),
                };
                (
                    pred,
                    abs,
                    out.relation_probs[0],
                    calibrator.apply(out.confidence),
                )
            } else {
                let ev = noul_evidence::assess(&item.premise, &item.hypothesis);
                lats.push(t0.elapsed().as_micros());
                let (ev_state, pt, _) = ev.outcome();
                let (pred, abs) = match ev_state {
                    "affirmative" => (Some(Assin2Entailment::Entailment), false),
                    "negative" | "conflicting" => (Some(Assin2Entailment::None), false),
                    _ => (None, true),
                };
                (
                    pred,
                    abs,
                    pt as f64,
                    calibrator.apply((pt.max(1.0 - pt)) as f64),
                )
            };
            preds.push(Assin2FinalPrediction {
                id: item.id.clone(),
                predicted,
                affirmative_prob: p_true,
                top_confidence: conf,
                abstained,
            });
        }
        let meta = FinalEvalExecMeta {
            candidate_id,
            submission_manifest_sha256: manifest_sha256,
            latencies_us: &lats,
            artifact_disk_bytes: artifact_bytes,
            weight_ram_bytes,
            encoder_calls: 0,
        };
        Ok(Ok(handle.score_assin2_full(&preds, &meta)?))
    } else {
        Ok(Err(format!(
            "Noul dataset `{dataset_id}` is neither 4-state Noul JSONL nor assin2"
        )))
    }
}

fn artifact_decision_to_pred(
    id: &str,
    dec: ArtifactDecision,
    calibrator: Option<&Calibrator>,
) -> IntentFinalPrediction {
    let raw_p = dec.confidence;
    let cal_p = calibrator.map(|c| c.apply(raw_p)).unwrap_or(raw_p);
    IntentFinalPrediction {
        id: id.to_string(),
        predicted_label: if dec.accepted { dec.intent } else { None },
        raw_top_prob: raw_p,
        calibrated_top_prob: cal_p,
        probs: BTreeMap::new(),
        abstained: !dec.accepted,
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_rel_path;

    #[test]
    fn resolve_rel_path_normalizes_windows_separators() {
        let unique = format!(
            "alr_fc_sep_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        let nested = root.join("nested/sub");
        std::fs::create_dir_all(&nested).unwrap();
        let target = root.join("evidence/sample.json");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, b"{}").unwrap();

        let resolved = resolve_rel_path(&nested, r"evidence\sample.json");
        assert_eq!(resolved, target);
        let _ = std::fs::remove_dir_all(&root);
    }
}
