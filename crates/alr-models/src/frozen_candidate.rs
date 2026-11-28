//! Frozen V5/V6 candidate artifacts, integrity manifests, and read-only final evaluator.
//!
//! Strictly separates development artifact creation from isolated final test scoring:
//! * Development code writes serialized artifacts, calibrators, thresholds, and raw
//!   validation predictions into a frozen directory (`models/frozen/v5/`).
//! * Final evaluation (`evaluate_submission_manifest`) verifies every SHA-256 digest
//!   before executing in read-only mode against `sealed_final_eval::FinalEvalHandle`,
//!   recording evaluations in an append-only ledger so each partition stays single-shot.

use crate::calibration::Calibrator;
use crate::classifiers::{ClassifierPrediction, DenseLinearClassifier, SparseLinearClassifier};
use crate::compression::{CompressedSparseClassifier, IndexedSharedSkillBank};
use crate::external_datasets::sealed_final_eval::{
    Assin2FinalPrediction, FinalEvalExecMeta, FinalEvalHandle, FinalEvalLedgerEntry,
    FullFinalEvalReport, IntentFinalPrediction, OrdinalFinalPrediction,
};
use crate::external_datasets::{sha256_file, sha256_hex, Assin2Entailment};
use crate::noul_predicates::{format_assin2_ordinal_pair, OrdinalScorePredictor};
use crate::noul_router::NoulBinaryDomainClassifier;
use crate::open_world::{
    accept_layered, extract_open_world_signals, LayeredGateConfig, PerIntentOvrBank,
    SparseClassCentroids,
};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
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
            if let Ok(FrozenModelArtifact::CompressedBinaryRef {
                binary_path,
                binary_sha256,
                ..
            }) = serde_json::from_slice::<FrozenModelArtifact>(&art_bytes)
            {
                verify_safe_rel_path(&binary_path)?;
                let bin_abs = base_dir.join(&binary_path);
                let (bin_dig, _) = sha256_file(&bin_abs).with_context(|| {
                    format!(
                        "missing compressed binary `{}` for `{}`",
                        bin_abs.display(),
                        cand.candidate_id
                    )
                })?;
                if bin_dig != binary_sha256 {
                    bail!(
                        "compressed binary SHA-256 mismatch for `{}`: expected `{binary_sha256}`, got `{bin_dig}`",
                        cand.candidate_id
                    );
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
    if rel.is_empty() || rel.contains("..") || rel.starts_with('/') || rel.starts_with('\\') {
        bail!("unsafe relative path in frozen manifest: `{rel}`");
    }
    Ok(())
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

        let report = match artifact {
            FrozenModelArtifact::SparseLinear {
                classifier,
                oos_threshold,
                ..
            } => {
                let items = handle.unlabeled_intent_inputs(&cand.dataset_id)?;
                let (preds, lats) = run_intent_classifier_eval(
                    &items,
                    &cal_file.calibrator,
                    oos_threshold,
                    |text| classifier.predict(text),
                );
                let meta = FinalEvalExecMeta {
                    candidate_id: &cand.candidate_id,
                    submission_manifest_sha256: &manifest.manifest_sha256,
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
                let (preds, lats) = run_intent_classifier_eval(
                    &items,
                    &cal_file.calibrator,
                    oos_threshold,
                    |text| classifier.predict(text),
                );
                let meta = FinalEvalExecMeta {
                    candidate_id: &cand.candidate_id,
                    submission_manifest_sha256: &manifest.manifest_sha256,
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
                verify_safe_rel_path(&binary_path)?;
                let bin_abs = base_dir.join(&binary_path);
                let (actual_sha, bin_size) = sha256_file(&bin_abs).with_context(|| {
                    format!(
                        "missing compressed binary `{}` for `{}`",
                        bin_abs.display(),
                        cand.candidate_id
                    )
                })?;
                if actual_sha != binary_sha256 {
                    bail!(
                        "compressed binary SHA-256 mismatch for `{}`: expected `{binary_sha256}`, got `{actual_sha}`",
                        cand.candidate_id
                    );
                }
                let raw = std::fs::read(&bin_abs)?;
                let classifier = CompressedSparseClassifier::from_binary_bytes(&raw)?;
                let ram = classifier.total_ram_bytes();
                let items = handle.unlabeled_intent_inputs(&cand.dataset_id)?;
                let (preds, lats) = run_intent_classifier_eval(
                    &items,
                    &cal_file.calibrator,
                    oos_threshold,
                    |text| classifier.predict(text),
                );
                let meta = FinalEvalExecMeta {
                    candidate_id: &cand.candidate_id,
                    submission_manifest_sha256: &manifest.manifest_sha256,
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
                    let cal_p = cal_file.calibrator.apply(sig.p_top_with_bg);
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
                    submission_manifest_sha256: &manifest.manifest_sha256,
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
                    let cal_p = cal_file.calibrator.apply(dec.prob_with_bg);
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
                    submission_manifest_sha256: &manifest.manifest_sha256,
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
                    bail!(
                        "candidate `{}` requires E5 encoder `{}` for final evaluation",
                        cand.candidate_id,
                        model_id
                    );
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
                    let cal_p = cal_file.calibrator.apply(p.confidence);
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
                    submission_manifest_sha256: &manifest.manifest_sha256,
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
                    let cal_conf = cal_file.calibrator.apply(raw_conf);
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
                    submission_manifest_sha256: &manifest.manifest_sha256,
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
                    let cal_conf = cal_file.calibrator.apply(op.confidence);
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
                    submission_manifest_sha256: &manifest.manifest_sha256,
                    latencies_us: &lats,
                    artifact_disk_bytes: cand.artifact_bytes,
                    weight_ram_bytes: ram,
                    encoder_calls: 0,
                };
                handle.score_assin2_ordinal_full(&preds, scale_min, &meta)?
            }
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
