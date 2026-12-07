//! `ALRKA1` — the unified ALR Knowledge Artifact.
//!
//! One versioned, capability-declaring container for everything a decision needs:
//! the quantized classifier, its vocabulary, positive and negative prototypes, the
//! background rejection head, per-intent thresholds, the calibration fitted for
//! *that* classifier, the rejection policy, provenance and an integrity manifest.
//!
//! Design rules that are enforced here, not documented elsewhere:
//!
//! * **Bounded parsing.** Every offset, length and count is validated against the
//!   file length before allocation; a section may not overlap another; duplicate or
//!   unexpected mandatory sections are rejected.
//! * **Independent section integrity.** Each section carries its own SHA-256, and
//!   the whole file has a trailing SHA-256. A checksum proves integrity, not
//!   authorship.
//! * **Capabilities are declarations, validated against contents.** An artifact that
//!   says `open_world` without a background head and a rejection policy is refused at
//!   load, not silently downgraded to closed-world argmax.
//! * **Calibration is bound to the classifier.** A calibrator fitted for another
//!   model digest is refused.
//! * **No code.** An artifact is data only: no executable section, no dynamic
//!   loading, no external paths.
//!
//! The format is deterministic: sections are written in ascending identifier order
//! with no padding, and metadata is serialized from sorted containers.

use crate::classifiers::{extract_sparse_tokens, SparseFeatureConfig, SparseVectorizer};
use crate::compact_verifier::CompactVerifier;
use crate::open_world::BG_LABEL;
use crate::semantic_compiler::SemanticCompilerModel;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::Path;

/// File magic. The trailing NULs keep the 8-byte field unambiguous.
pub const ARTIFACT_MAGIC: &[u8; 8] = b"ALRKA1\0\0";
/// Format version understood by this reader/writer.
pub const ARTIFACT_FORMAT_VERSION: u16 = 1;
/// Hard ceiling on a whole artifact file.
pub const MAX_ARTIFACT_BYTES: usize = 512 * 1024 * 1024;
/// Hard ceiling on one section.
pub const MAX_SECTION_BYTES: usize = 256 * 1024 * 1024;
/// Header is fixed: magic, version, flags, count, header bytes, table bytes, total.
pub const HEADER_BYTES: usize = 32;
/// One table entry: id, flags, offset, length, sha256.
pub const SECTION_ENTRY_BYTES: usize = 48;
/// Trailing whole-file digest.
pub const TRAILER_BYTES: usize = 32;
/// Upper bound on the number of sections.
pub const MAX_SECTIONS: usize = 16;

/// Read through a single opened handle, never allocating from an unchecked
/// path length or reading past the configured ceiling plus a sentinel byte.
/// The second size check also catches growth after the initial stat.
pub fn read_artifact_bounded(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let limit = limit.min(MAX_ARTIFACT_BYTES);
    // Reject an existing special file before open (opening a FIFO on Unix
    // could otherwise block). Recheck the opened handle, not just the path.
    let initial = std::fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    if !initial.is_file() || initial.len() > limit as u64 {
        bail!(
            "{} is not a regular artifact file within the {limit}-byte ceiling",
            path.display()
        );
    }
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let metadata = file
        .metadata()
        .with_context(|| format!("stat {}", path.display()))?;
    if !metadata.is_file() {
        bail!("{} is not a regular artifact file", path.display());
    }
    if metadata.len() > limit as u64 {
        bail!(
            "{} is larger than the artifact ceiling ({limit} bytes)",
            path.display()
        );
    }
    let mut raw = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut raw)
        .with_context(|| format!("read {}", path.display()))?;
    if raw.len() > limit {
        bail!(
            "{} is larger than the artifact ceiling ({limit} bytes)",
            path.display()
        );
    }
    Ok(raw)
}

/// Declared decision capability. A closed-world classifier is *not* automatically
/// a reliable open-world decision artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Single-label choice over the artifact's intents.
    Choice,
    /// Contradiction / "noul" decisions.
    Noul,
    /// Ordinal scoring.
    Score,
    /// Argmax over known intents only.
    ClosedWorld,
    /// Can distinguish unknown input using the embedded rejection head.
    OpenWorld,
    /// Confidence is calibrated for this classifier.
    Calibrated,
    /// Weights are quantized.
    Compressed,
    /// A semantic verifier may be consulted by the runtime (not stored here).
    SemanticVerification,
    /// Artifact is a continual-learning checkpoint.
    ContinualCheckpoint,
    /// A compact candidate-conditioned verifier is embedded and may veto the
    /// classifier's top intent. Requires an `open_world` rejection policy.
    CompactVerification,
    /// A compiled V9 semantic representation (`ALRSR1`) is embedded for
    /// candidate-conditioned Dynamic Choice and semantic compatibility.
    SemanticRepresentation,
}

impl Capability {
    pub fn as_str(self) -> &'static str {
        match self {
            Capability::Choice => "choice",
            Capability::Noul => "noul",
            Capability::Score => "score",
            Capability::ClosedWorld => "closed_world",
            Capability::OpenWorld => "open_world",
            Capability::Calibrated => "calibrated",
            Capability::Compressed => "compressed",
            Capability::SemanticVerification => "semantic_verification",
            Capability::ContinualCheckpoint => "continual_checkpoint",
            Capability::CompactVerification => "compact_verification",
            Capability::SemanticRepresentation => "semantic_representation",
        }
    }
}

/// Weight quantization actually stored in the artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantization {
    /// One signed byte per weight, per-feature row scale.
    Int8,
    /// Two nibbles per byte, values `-7..=7`, per-feature row scale.
    Int4,
}

impl Quantization {
    pub fn bits(self) -> u32 {
        match self {
            Quantization::Int8 => 8,
            Quantization::Int4 => 4,
        }
    }
}

/// Vocabulary, IDF weights and the exact feature configuration used at training
/// time. Reusing this schema is what makes an artifact reproducible.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeatureSchema {
    pub config: SparseFeatureConfig,
    pub vocab: Vec<String>,
    pub idf: Vec<f32>,
}

/// Quantized classifier rows, feature-major: `rows[f * num_classes + c]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClassifierSection {
    pub quant: Quantization,
    pub classes: Vec<String>,
    pub bias: Vec<f32>,
    /// One scale per feature (row maximum / 127 or / 7).
    pub row_scales: Vec<f32>,
    /// Raw quantized weights: `vocab.len() * classes.len()` bytes (int8) or
    /// `vocab.len() * ceil(classes.len() / 2)` bytes (int4, low nibble first).
    pub weights: Vec<u8>,
}

/// Sparse prototype stored as L2-normalized feature weights.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Prototype {
    pub label: String,
    pub features: Vec<(u32, f32)>,
}

impl Prototype {
    pub fn norm(&self) -> f32 {
        self.features.iter().map(|(_, w)| w * w).sum::<f32>().sqrt()
    }

    /// Dot product against an L2-normalized query vector.
    pub fn similarity(&self, query: &[(u32, f32)]) -> f64 {
        let mut map: HashMap<u32, f32> = HashMap::with_capacity(query.len());
        for (id, w) in query {
            map.insert(*id, *w);
        }
        self.features
            .iter()
            .filter_map(|(id, w)| map.get(id).map(|q| (*w as f64) * (*q as f64)))
            .sum()
    }
}

/// Background rejection head metadata. Its class row lives in the classifier; this
/// section records how the background logit and energy were fitted.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackgroundHead {
    pub label: String,
    pub energy_mean_known: f64,
    pub energy_std_known: f64,
    pub calibrated_far_on_calibration: f64,
    pub positive_rows: usize,
    pub negative_rows: usize,
}

/// Rejection policy. `profile = "closed_world"` accepts the argmax deliberately.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RejectionConfig {
    pub profile: String,
    pub min_top_prob: f64,
    pub min_bg_logit_margin: f64,
    pub min_pos_proto_sim: f64,
    pub max_bg_proto_sim: f64,
    pub min_known_energy: f64,
    #[serde(default)]
    pub per_class_min_prob: BTreeMap<String, f64>,
    /// Optional integrated rejection combiner: `[intercept, top_prob,
    /// bg_logit_margin, pos_proto_sim, bg_proto_sim, known_energy,
    /// support_density]`, applied to fixed feature scales. When present it is the
    /// primary decision and the individual floors above are secondary guards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combiner: Option<Vec<f64>>,
    #[serde(default)]
    pub min_combined: f64,
    pub fitted_on: String,
}

/// Number of coefficients in a rejection combiner (intercept + six signals).
pub const COMBINER_COEFFICIENTS: usize = 7;

/// Fixed feature scales keep the combiner portable across artifacts.
fn combined_features(signals: &ArtifactSignals) -> [f64; COMBINER_COEFFICIENTS] {
    [
        1.0,
        signals.top_prob,
        signals.bg_logit_margin / 5.0,
        signals.pos_proto_sim,
        signals.bg_proto_sim,
        signals.known_energy / 10.0,
        signals.support_density,
    ]
}

fn combined_score(weights: &[f64], signals: &ArtifactSignals) -> f64 {
    combined_features(signals)
        .iter()
        .zip(weights.iter())
        .map(|(x, w)| x * w)
        .sum()
}

/// Calibration bound to the classifier digest it was fitted on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactCalibration {
    pub method: String,
    pub temperature: f64,
    pub ece: f64,
    pub brier: f64,
    pub nll: f64,
    pub samples: usize,
    pub fitted_on: String,
    pub classifier_sha256: String,
}

/// Split-conformal prediction-set configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConformalConfig {
    pub alpha: f64,
    pub qhat: f64,
    pub samples: usize,
}

/// Where the artifact came from. Missing components are named, never invented.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Provenance {
    pub artifact_id: String,
    pub dataset_id: String,
    pub source_revision: String,
    pub dataset_revision: String,
    pub created_at: String,
    pub pipeline: String,
    pub train_rows: usize,
    pub calibration_rows: usize,
    pub validation_rows: usize,
    pub seeds: Vec<u64>,
    #[serde(default)]
    pub missing_components: Vec<String>,
    #[serde(default)]
    pub supersedes: Option<String>,
    #[serde(default)]
    pub migrated_from: Option<String>,
}

/// Signals computed for one query. Also what the audit harness records.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactSignals {
    pub top_intent: String,
    pub top_prob: f64,
    pub second_prob: f64,
    pub margin: f64,
    pub background_prob: f64,
    pub bg_logit: f64,
    pub bg_logit_margin: f64,
    pub known_energy: f64,
    pub pos_proto_sim: f64,
    pub bg_proto_sim: f64,
    pub support_density: f64,
    pub matched_tokens: usize,
    pub total_tokens: usize,
}

/// Outcome of one artifact decision.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactDecision {
    pub accepted: bool,
    pub intent: Option<String>,
    pub confidence: f64,
    pub calibrated: bool,
    pub rejection_reason: Option<String>,
    pub signals: ArtifactSignals,
    pub capabilities_used: Vec<String>,
}

/// The unified artifact in memory.
#[derive(Debug, Clone)]
pub struct KnowledgeArtifact {
    pub capabilities: BTreeSet<Capability>,
    pub feature_schema: FeatureSchema,
    pub classifier: ClassifierSection,
    pub positive_prototypes: Vec<Prototype>,
    pub negative_prototypes: Vec<Prototype>,
    pub background: Option<BackgroundHead>,
    pub rejection: Option<RejectionConfig>,
    pub calibration: Option<ArtifactCalibration>,
    pub conformal: Option<ConformalConfig>,
    /// Optional compact candidate-conditioned verifier. It is advisory: a low
    /// alignment score can veto the top intent, a high score never authorizes
    /// an action.
    pub semantic_verifier: Option<CompactVerifier>,
    /// Optional compiled V9 candidate-conditioned semantic representation (`ALRSR1`).
    pub semantic_representation: Option<SemanticCompilerModel>,
    pub provenance: Provenance,
    vocab_index: HashMap<String, u32>,
}

const SEC_CAPABILITIES: u16 = 1;
const SEC_FEATURE_SCHEMA: u16 = 2;
const SEC_CLASSIFIER: u16 = 3;
const SEC_POSITIVE_PROTOTYPES: u16 = 4;
const SEC_NEGATIVE_PROTOTYPES: u16 = 5;
const SEC_BACKGROUND: u16 = 6;
const SEC_CALIBRATION: u16 = 8;
const SEC_REJECTION: u16 = 9;
const SEC_CONFORMAL: u16 = 10;
const SEC_PROVENANCE: u16 = 11;
/// Optional forward-compatible extension. A V8.3 reader rejects an artifact
/// carrying this section instead of ignoring it, which is the safe failure mode.
const SEC_SEMANTIC_VERIFIER: u16 = 12;
/// Optional V9 compiled semantic representation (`ALRSR1`).
const SEC_SEMANTIC_REPRESENTATION: u16 = 13;

/// Optional decision components of an artifact, grouped so construction stays
/// readable (and inside the clippy argument budget).
#[derive(Debug, Clone, Default)]
pub struct ArtifactOptions {
    pub background: Option<BackgroundHead>,
    pub rejection: Option<RejectionConfig>,
    pub calibration: Option<ArtifactCalibration>,
    pub conformal: Option<ConformalConfig>,
    pub semantic_verifier: Option<CompactVerifier>,
    pub semantic_representation: Option<SemanticCompilerModel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CapabilitySection {
    capabilities: Vec<Capability>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ClassifierMeta {
    pub quant: Quantization,
    pub classes: Vec<String>,
    pub bias: Vec<f32>,
    pub row_scales: Vec<f32>,
    pub num_features: usize,
    pub weights_len: usize,
}

impl KnowledgeArtifact {
    /// Build from components, normalizing prototypes and deriving the vocabulary
    /// index. Does not validate capability consistency — call [`Self::validate`].
    pub fn new(
        capabilities: impl IntoIterator<Item = Capability>,
        feature_schema: FeatureSchema,
        classifier: ClassifierSection,
        positive_prototypes: Vec<Prototype>,
        negative_prototypes: Vec<Prototype>,
        options: ArtifactOptions,
        provenance: Provenance,
    ) -> Self {
        let mut artifact = Self {
            capabilities: capabilities.into_iter().collect(),
            feature_schema,
            classifier,
            positive_prototypes,
            negative_prototypes,
            background: options.background,
            rejection: options.rejection,
            calibration: options.calibration,
            conformal: options.conformal,
            semantic_verifier: options.semantic_verifier,
            semantic_representation: options.semantic_representation,
            provenance,
            vocab_index: HashMap::new(),
        };
        artifact.rebuild_index();
        artifact
    }

    fn rebuild_index(&mut self) {
        self.vocab_index = self
            .feature_schema
            .vocab
            .iter()
            .enumerate()
            .map(|(idx, token)| (token.clone(), idx as u32))
            .collect();
    }

    pub fn num_features(&self) -> usize {
        self.feature_schema.vocab.len()
    }

    pub fn num_classes(&self) -> usize {
        self.classifier.classes.len()
    }

    /// SHA-256 of the serialized classifier payload. Calibration is bound to it.
    pub fn classifier_sha256(&self) -> String {
        let meta = ClassifierMeta {
            quant: self.classifier.quant,
            classes: self.classifier.classes.clone(),
            bias: self.classifier.bias.clone(),
            row_scales: self.classifier.row_scales.clone(),
            num_features: self.num_features(),
            weights_len: self.classifier.weights.len(),
        };
        let payload = pack_json_and_blob(&meta, &self.classifier.weights)
            .expect("classifier metadata is serializable");
        sha256_hex(&payload)
    }

    /// Semantic and capability validation. Called by the writer and the reader.
    pub fn validate(&self) -> Result<()> {
        if self.capabilities.is_empty() {
            bail!("artifact declares no capabilities");
        }
        if !self.capabilities.contains(&Capability::ClosedWorld)
            && !self.capabilities.contains(&Capability::OpenWorld)
        {
            bail!("artifact must declare closed_world or open_world");
        }
        if !self.capabilities.contains(&Capability::Compressed) {
            bail!("every ALRKA1 classifier is quantized and must declare `compressed`");
        }
        if self.feature_schema.vocab.is_empty() {
            bail!("feature schema has no vocabulary");
        }
        if self.feature_schema.vocab.len() != self.feature_schema.idf.len() {
            bail!(
                "vocabulary/idf length mismatch: {} vs {}",
                self.feature_schema.vocab.len(),
                self.feature_schema.idf.len()
            );
        }
        if self.classifier.classes.is_empty() {
            bail!("classifier has no classes");
        }
        let mut seen = BTreeSet::new();
        for class in &self.classifier.classes {
            if class.trim().is_empty() {
                bail!("classifier contains an empty class label");
            }
            if !seen.insert(class) {
                bail!("duplicate class label `{class}`");
            }
        }
        if self.classifier.bias.len() != self.classifier.classes.len() {
            bail!("bias length does not match the class count");
        }
        let features = self.num_features();
        let classes = self.num_classes();
        if self.classifier.row_scales.len() != features {
            bail!(
                "row scale count {} does not match the vocabulary {}",
                self.classifier.row_scales.len(),
                features
            );
        }
        let expected = match self.classifier.quant {
            Quantization::Int8 => features.saturating_mul(classes),
            Quantization::Int4 => features.saturating_mul(classes.div_ceil(2)),
        };
        if self.classifier.weights.len() != expected {
            bail!(
                "weight bytes {} do not match the expected {} for {:?}",
                self.classifier.weights.len(),
                expected,
                self.classifier.quant
            );
        }
        for (idx, scale) in self.classifier.row_scales.iter().enumerate() {
            finite("row_scale", idx as f64, *scale as f64)?;
            if *scale < 0.0 {
                bail!("negative row scale at feature {idx}");
            }
        }
        for (idx, bias) in self.classifier.bias.iter().enumerate() {
            finite("bias", idx as f64, *bias as f64)?;
        }
        for (idx, idf) in self.feature_schema.idf.iter().enumerate() {
            finite("idf", idx as f64, *idf as f64)?;
            if *idf < 0.0 {
                bail!("negative idf at feature {idx}");
            }
        }
        for proto in self
            .positive_prototypes
            .iter()
            .chain(self.negative_prototypes.iter())
        {
            if proto.features.is_empty() {
                bail!("prototype `{}` has no features", proto.label);
            }
            for (id, weight) in &proto.features {
                if *id as usize >= features {
                    bail!(
                        "prototype `{}` references feature {} beyond the vocabulary",
                        proto.label,
                        id
                    );
                }
                finite("prototype weight", 0.0, *weight as f64)?;
            }
            let norm = proto.norm();
            if !norm.is_finite() || norm <= 0.0 {
                bail!("prototype `{}` has zero norm", proto.label);
            }
        }
        if let Some(cal) = &self.calibration {
            if !cal.temperature.is_finite() || cal.temperature <= 0.0 {
                bail!("calibration temperature must be positive");
            }
            finite("calibration ece", 0.0, cal.ece)?;
            finite("calibration brier", 0.0, cal.brier)?;
            finite("calibration nll", 0.0, cal.nll)?;
            if cal.classifier_sha256 != self.classifier_sha256() {
                bail!(
                    "calibration is bound to classifier {} but this artifact's classifier is {}",
                    cal.classifier_sha256,
                    self.classifier_sha256()
                );
            }
        }
        if let Some(conf) = &self.conformal {
            if !(0.0..1.0).contains(&conf.alpha) {
                bail!("conformal alpha must be within 0..1");
            }
            finite("conformal qhat", 0.0, conf.qhat)?;
        }
        if let Some(background) = &self.background {
            finite("background energy mean", 0.0, background.energy_mean_known)?;
            finite("background energy std", 0.0, background.energy_std_known)?;
            if !self
                .classifier
                .classes
                .iter()
                .any(|c| is_background_label(c))
            {
                bail!("background head declared but the classifier has no background class row");
            }
        }
        if let Some(rejection) = &self.rejection {
            if !matches!(rejection.profile.as_str(), "open_world" | "closed_world") {
                bail!("rejection profile `{}` is not supported", rejection.profile);
            }
            for (name, value) in [
                ("min_top_prob", rejection.min_top_prob),
                ("min_bg_logit_margin", rejection.min_bg_logit_margin),
                ("min_pos_proto_sim", rejection.min_pos_proto_sim),
                ("max_bg_proto_sim", rejection.max_bg_proto_sim),
                ("min_known_energy", rejection.min_known_energy),
            ] {
                finite(name, 0.0, value)?;
            }
            if let Some(combiner) = &rejection.combiner {
                if combiner.len() != COMBINER_COEFFICIENTS {
                    bail!(
                        "rejection combiner has {} coefficients, expected {COMBINER_COEFFICIENTS}",
                        combiner.len()
                    );
                }
                for coefficient in combiner {
                    finite("combiner coefficient", 0.0, *coefficient)?;
                }
                finite("min_combined", 0.0, rejection.min_combined)?;
            }
            for (class, threshold) in &rejection.per_class_min_prob {
                if !self.classifier.classes.iter().any(|c| c == class) {
                    bail!("per-class threshold references unknown class `{class}`");
                }
                if !(0.0..=1.0).contains(threshold) {
                    bail!("per-class threshold for `{class}` is outside 0..=1");
                }
            }
        }

        // Capability declarations must be backed by contents.
        if self.capabilities.contains(&Capability::OpenWorld) {
            if self.background.is_none() {
                bail!("open_world declared without a background rejection head");
            }
            let rejection = self
                .rejection
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("open_world declared without a rejection policy"))?;
            if rejection.profile != "open_world" {
                bail!("open_world declared but the rejection profile is closed_world");
            }
            if self.negative_prototypes.is_empty() {
                bail!("open_world declared without negative prototype evidence");
            }
            if self.positive_prototypes.is_empty() {
                bail!("open_world declared without positive prototype evidence");
            }
        }
        if self.capabilities.contains(&Capability::Calibrated) && self.calibration.is_none() {
            bail!("calibrated declared without a calibration section");
        }
        let declares_verifier = self.capabilities.contains(&Capability::CompactVerification);
        if declares_verifier != self.semantic_verifier.is_some() {
            bail!(
                "`compact_verification` and the semantic verifier section must be declared together"
            );
        }
        if let Some(verifier) = &self.semantic_verifier {
            verifier.validate()?;
            if !self.capabilities.contains(&Capability::OpenWorld) {
                bail!("a compact verifier veto requires an open_world rejection policy");
            }
            for label in verifier.spec.descriptions.keys() {
                if !self.classifier.classes.iter().any(|class| class == label) {
                    bail!("verifier describes unknown class `{label}`");
                }
            }
        }
        let declares_sem_repr = self
            .capabilities
            .contains(&Capability::SemanticRepresentation);
        if declares_sem_repr != self.semantic_representation.is_some() {
            bail!("`semantic_representation` capability and section must be declared together");
        }
        if let Some(repr) = &self.semantic_representation {
            repr.validate()?;
        }
        if self.capabilities.contains(&Capability::Score) && declares_sem_repr {
            let has_score_spec = self
                .semantic_representation
                .as_ref()
                .is_some_and(|r| r.spec.v94.is_some() || r.spec.v95.is_some());
            if !has_score_spec {
                bail!("`score` capability declared with `semantic_representation` requires a Score spec (`v94` or `v95`)");
            }
        }
        if self.capabilities.contains(&Capability::Compressed) && self.classifier.quant.bits() >= 32
        {
            bail!("compressed declared without quantized weights");
        }
        Ok(())
    }

    /// Returns `true` only when the artifact explicitly declares both `Capability::Choice`
    /// and `Capability::SemanticRepresentation` and embeds a validated semantic representation.
    pub fn supports_semantic_choice(&self) -> bool {
        self.capabilities.contains(&Capability::Choice)
            && self
                .capabilities
                .contains(&Capability::SemanticRepresentation)
            && self.semantic_representation.is_some()
    }

    /// Returns `true` only when the artifact explicitly declares both `Capability::Noul`
    /// and `Capability::SemanticRepresentation` and embeds a validated Noul head (`v93` or `v95`).
    pub fn supports_semantic_noul(&self) -> bool {
        self.capabilities.contains(&Capability::Noul)
            && self
                .capabilities
                .contains(&Capability::SemanticRepresentation)
            && self
                .semantic_representation
                .as_ref()
                .is_some_and(|r| r.spec.v93.is_some() || r.spec.v95.is_some())
    }

    /// Returns `true` only when the artifact explicitly declares both `Capability::Score`
    /// and `Capability::SemanticRepresentation` and embeds a validated Score head (`v94` or `v95`).
    /// `SemanticRepresentation` alone NEVER implies `Score` capability.
    pub fn supports_semantic_score(&self) -> bool {
        self.capabilities.contains(&Capability::Score)
            && self
                .capabilities
                .contains(&Capability::SemanticRepresentation)
            && self
                .semantic_representation
                .as_ref()
                .is_some_and(|r| r.spec.v94.is_some() || r.spec.v95.is_some())
    }

    /// Deterministic serialization.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let mut sections: Vec<(u16, Vec<u8>)> = Vec::new();
        sections.push((
            SEC_CAPABILITIES,
            serde_json::to_vec(&CapabilitySection {
                capabilities: self.capabilities.iter().copied().collect(),
            })?,
        ));
        sections.push((
            SEC_FEATURE_SCHEMA,
            serde_json::to_vec(&self.feature_schema)?,
        ));
        let meta = ClassifierMeta {
            quant: self.classifier.quant,
            classes: self.classifier.classes.clone(),
            bias: self.classifier.bias.clone(),
            row_scales: self.classifier.row_scales.clone(),
            num_features: self.num_features(),
            weights_len: self.classifier.weights.len(),
        };
        sections.push((
            SEC_CLASSIFIER,
            pack_json_and_blob(&meta, &self.classifier.weights)?,
        ));
        sections.push((
            SEC_POSITIVE_PROTOTYPES,
            serde_json::to_vec(&self.positive_prototypes)?,
        ));
        sections.push((
            SEC_NEGATIVE_PROTOTYPES,
            serde_json::to_vec(&self.negative_prototypes)?,
        ));
        if let Some(background) = &self.background {
            sections.push((SEC_BACKGROUND, serde_json::to_vec(background)?));
        }
        if let Some(calibration) = &self.calibration {
            sections.push((SEC_CALIBRATION, serde_json::to_vec(calibration)?));
        }
        if let Some(rejection) = &self.rejection {
            sections.push((SEC_REJECTION, serde_json::to_vec(rejection)?));
        }
        if let Some(conformal) = &self.conformal {
            sections.push((SEC_CONFORMAL, serde_json::to_vec(conformal)?));
        }
        if let Some(verifier) = &self.semantic_verifier {
            sections.push((SEC_SEMANTIC_VERIFIER, verifier.to_section_bytes()?));
        }
        if let Some(repr) = &self.semantic_representation {
            sections.push((SEC_SEMANTIC_REPRESENTATION, repr.to_section_bytes()?));
        }
        sections.push((SEC_PROVENANCE, serde_json::to_vec(&self.provenance)?));
        sections.sort_by_key(|(id, _)| *id);
        if sections.len() > MAX_SECTIONS {
            bail!(
                "artifact needs {} sections, more than {MAX_SECTIONS}",
                sections.len()
            );
        }

        let table_bytes = sections.len() * SECTION_ENTRY_BYTES;
        let payload_start = HEADER_BYTES + table_bytes;
        let payload_len: usize = sections.iter().map(|(_, body)| body.len()).sum();
        let total = payload_start + payload_len + TRAILER_BYTES;
        if total > MAX_ARTIFACT_BYTES {
            bail!("artifact would be {total} bytes, above {MAX_ARTIFACT_BYTES}");
        }
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(ARTIFACT_MAGIC);
        out.extend_from_slice(&ARTIFACT_FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&(sections.len() as u32).to_le_bytes());
        out.extend_from_slice(&(HEADER_BYTES as u32).to_le_bytes());
        out.extend_from_slice(&(table_bytes as u32).to_le_bytes());
        out.extend_from_slice(&(total as u64).to_le_bytes());

        let mut offset = payload_start as u32;
        for (id, body) in &sections {
            if body.len() > MAX_SECTION_BYTES {
                bail!("section {id} is larger than {MAX_SECTION_BYTES} bytes");
            }
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&sha256_bytes(body));
            out.extend_from_slice(&0u32.to_le_bytes()); // reserved
            offset += body.len() as u32;
        }
        for (_, body) in &sections {
            out.extend_from_slice(body);
        }
        let digest = sha256_bytes(&out);
        out.extend_from_slice(&digest);
        debug_assert_eq!(out.len(), total);
        Ok(out)
    }

    /// Bounded reader. Rejects before allocating on every malformed input tested.
    pub fn from_bytes(raw: &[u8]) -> Result<Self> {
        if raw.len() < HEADER_BYTES + TRAILER_BYTES {
            bail!("artifact is shorter than the header and trailer");
        }
        if raw.len() > MAX_ARTIFACT_BYTES {
            bail!("artifact is larger than {MAX_ARTIFACT_BYTES} bytes");
        }
        if &raw[..8] != ARTIFACT_MAGIC {
            bail!("not an ALRKA1 artifact (bad magic)");
        }
        let version = u16::from_le_bytes([raw[8], raw[9]]);
        if version != ARTIFACT_FORMAT_VERSION {
            bail!("unsupported artifact version {version}");
        }
        let flags = u16::from_le_bytes([raw[10], raw[11]]);
        if flags != 0 {
            bail!("unsupported artifact flags 0x{flags:04x}");
        }
        let count = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]) as usize;
        let header_bytes = u32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]) as usize;
        let table_bytes = u32::from_le_bytes([raw[20], raw[21], raw[22], raw[23]]) as usize;
        let total = u64::from_le_bytes([
            raw[24], raw[25], raw[26], raw[27], raw[28], raw[29], raw[30], raw[31],
        ]) as usize;
        if header_bytes != HEADER_BYTES {
            bail!("unexpected header size {header_bytes}");
        }
        if total != raw.len() {
            bail!(
                "declared total {total} does not match the file length {}",
                raw.len()
            );
        }
        if count == 0 || count > MAX_SECTIONS {
            bail!("section count {count} is outside 1..={MAX_SECTIONS}");
        }
        if table_bytes != count * SECTION_ENTRY_BYTES {
            bail!("section table size {table_bytes} is inconsistent with {count} sections");
        }
        let payload_start = HEADER_BYTES + table_bytes;
        let payload_end = raw.len() - TRAILER_BYTES;
        if payload_start > payload_end {
            bail!("section table runs past the payload");
        }
        let expected = &raw[payload_end..];
        if sha256_bytes(&raw[..payload_end]).as_slice() != expected {
            bail!("artifact integrity check failed (whole-file SHA-256)");
        }

        let mut entries: Vec<(u16, usize, usize, [u8; 32])> = Vec::with_capacity(count);
        let mut previous_end = payload_start;
        let mut previous_id: Option<u16> = None;
        for index in 0..count {
            let base = HEADER_BYTES + index * SECTION_ENTRY_BYTES;
            let id = u16::from_le_bytes([raw[base], raw[base + 1]]);
            let section_flags = u16::from_le_bytes([raw[base + 2], raw[base + 3]]);
            let offset =
                u32::from_le_bytes([raw[base + 4], raw[base + 5], raw[base + 6], raw[base + 7]])
                    as usize;
            let len =
                u32::from_le_bytes([raw[base + 8], raw[base + 9], raw[base + 10], raw[base + 11]])
                    as usize;
            let mut digest = [0u8; 32];
            digest.copy_from_slice(&raw[base + 12..base + 44]);
            let reserved = u32::from_le_bytes([
                raw[base + 44],
                raw[base + 45],
                raw[base + 46],
                raw[base + 47],
            ]);
            if reserved != 0 {
                bail!("section {id} uses reserved table bytes");
            }
            if section_flags != 0 {
                bail!("section {id} declares unsupported flags 0x{section_flags:04x}");
            }
            if let Some(previous) = previous_id {
                if id <= previous {
                    bail!("section identifiers are not strictly ascending ({previous} then {id})");
                }
            }
            previous_id = Some(id);
            if !matches!(
                id,
                SEC_CAPABILITIES
                    | SEC_FEATURE_SCHEMA
                    | SEC_CLASSIFIER
                    | SEC_POSITIVE_PROTOTYPES
                    | SEC_NEGATIVE_PROTOTYPES
                    | SEC_BACKGROUND
                    | SEC_CALIBRATION
                    | SEC_REJECTION
                    | SEC_CONFORMAL
                    | SEC_PROVENANCE
                    | SEC_SEMANTIC_VERIFIER
                    | SEC_SEMANTIC_REPRESENTATION
            ) {
                bail!("unexpected mandatory section {id}");
            }
            if len == 0 {
                bail!("section {id} is empty");
            }
            if len > MAX_SECTION_BYTES {
                bail!("section {id} exceeds {MAX_SECTION_BYTES} bytes");
            }
            if offset < previous_end {
                bail!("section {id} overlaps the previous section or the table");
            }
            let end = offset
                .checked_add(len)
                .ok_or_else(|| anyhow::anyhow!("section {id} offset overflows"))?;
            if end > payload_end {
                bail!("section {id} runs past the payload");
            }
            if sha256_bytes(&raw[offset..end]) != digest {
                bail!("section {id} failed its integrity check");
            }
            entries.push((id, offset, len, digest));
            previous_end = end;
        }

        let mut capabilities = BTreeSet::new();
        let mut feature_schema = None;
        let mut classifier = None;
        let mut positive = Vec::new();
        let mut negative = Vec::new();
        let mut background = None;
        let mut calibration = None;
        let mut rejection = None;
        let mut conformal = None;
        let mut semantic_verifier = None;
        let mut semantic_representation = None;
        let mut provenance = None;

        for (id, offset, len, _) in &entries {
            let body = &raw[*offset..*offset + *len];
            match *id {
                SEC_CAPABILITIES => {
                    let section: CapabilitySection = parse_json(body, "capabilities")?;
                    capabilities = section.capabilities.into_iter().collect();
                }
                SEC_FEATURE_SCHEMA => feature_schema = Some(parse_json(body, "feature schema")?),
                SEC_CLASSIFIER => {
                    let (meta, weights): (ClassifierMeta, &[u8]) =
                        unpack_json_and_blob(body, "classifier")?;
                    classifier = Some(ClassifierSection {
                        quant: meta.quant,
                        classes: meta.classes,
                        bias: meta.bias,
                        row_scales: meta.row_scales,
                        weights: weights.to_vec(),
                    });
                }
                SEC_POSITIVE_PROTOTYPES => {
                    positive = parse_json(body, "positive prototypes")?;
                }
                SEC_NEGATIVE_PROTOTYPES => {
                    negative = parse_json(body, "negative prototypes")?;
                }
                SEC_BACKGROUND => background = Some(parse_json(body, "background head")?),
                SEC_CALIBRATION => calibration = Some(parse_json(body, "calibration")?),
                SEC_REJECTION => rejection = Some(parse_json(body, "rejection policy")?),
                SEC_CONFORMAL => conformal = Some(parse_json(body, "conformal")?),
                SEC_PROVENANCE => provenance = Some(parse_json(body, "provenance")?),
                SEC_SEMANTIC_VERIFIER => {
                    semantic_verifier = Some(CompactVerifier::from_section_bytes(body)?)
                }
                SEC_SEMANTIC_REPRESENTATION => {
                    semantic_representation = Some(SemanticCompilerModel::from_section_bytes(body)?)
                }
                _ => unreachable!("validated above"),
            }
        }

        let artifact = Self {
            capabilities,
            feature_schema: feature_schema
                .ok_or_else(|| anyhow::anyhow!("artifact has no feature schema section"))?,
            classifier: classifier
                .ok_or_else(|| anyhow::anyhow!("artifact has no classifier section"))?,
            positive_prototypes: positive,
            negative_prototypes: negative,
            background,
            rejection,
            calibration,
            conformal,
            semantic_verifier,
            semantic_representation,
            provenance: provenance
                .ok_or_else(|| anyhow::anyhow!("artifact has no provenance section"))?,
            vocab_index: HashMap::new(),
        };
        let mut artifact = artifact;
        if artifact.num_features() != artifact.classifier.row_scales.len() {
            bail!("feature schema and classifier disagree on the vocabulary size");
        }
        artifact.rebuild_index();
        artifact.validate()?;
        Ok(artifact)
    }

    /// Read an artifact from disk with a size ceiling.
    pub fn load(path: &Path) -> Result<Self> {
        let raw = read_artifact_bounded(path, MAX_ARTIFACT_BYTES)?;
        Self::from_bytes(&raw)
    }

    pub fn save(&self, path: &Path) -> Result<usize> {
        let bytes = self.to_bytes()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        std::fs::write(path, &bytes).with_context(|| format!("write {}", path.display()))?;
        Ok(bytes.len())
    }

    /// Score one text. Never panics on user input: unknown tokens simply miss.
    pub fn decide(&self, text: &str) -> ArtifactDecision {
        self.decide_internal(text, true)
    }

    /// Classifier plus the integrated rejection combiner, without the optional
    /// compact verifier. The production cascade uses this at T2 so the verifier
    /// remains a distinct, observable T3 decision; the artifact endpoint keeps
    /// using [`Self::decide`], which applies both.
    pub fn decide_base(&self, text: &str) -> ArtifactDecision {
        self.decide_internal(text, false)
    }

    fn decide_internal(&self, text: &str, apply_verifier: bool) -> ArtifactDecision {
        let (_query, signals) = self.score(text);
        let capabilities_used = {
            let mut used = vec!["closed_world".to_string()];
            if self.calibration.is_some() {
                used.push("calibrated".to_string());
            }
            if self.capabilities.contains(&Capability::OpenWorld) {
                used.push("open_world".to_string());
            }
            if self.semantic_verifier.is_some() {
                used.push("compact_verification".to_string());
            }
            used
        };

        let rejection = match &self.rejection {
            Some(policy) if policy.profile == "open_world" => policy,
            _ => {
                return ArtifactDecision {
                    accepted: true,
                    intent: Some(signals.top_intent.clone()),
                    confidence: signals.top_prob,
                    calibrated: self.calibration.is_some(),
                    rejection_reason: None,
                    signals,
                    capabilities_used,
                }
            }
        };

        let threshold = rejection
            .per_class_min_prob
            .get(&signals.top_intent)
            .copied()
            .map(|class_threshold| class_threshold.max(rejection.min_top_prob))
            .unwrap_or(rejection.min_top_prob);
        let mut reason = if let Some(weights) = &rejection.combiner {
            // The combiner output is an "unknownness" score: higher means less
            // like a known input. Inputs at or above the threshold are refused.
            let score = combined_score(weights, &signals);
            if score >= rejection.min_combined {
                Some(format!(
                    "combined rejection score {score:.4} at or above the {:.4} threshold",
                    rejection.min_combined
                ))
            } else {
                None
            }
        } else if signals.top_prob < threshold {
            Some(format!(
                "top_prob {:.4} below the {:.4} threshold",
                signals.top_prob, threshold
            ))
        } else if signals.bg_logit_margin < rejection.min_bg_logit_margin {
            Some(format!(
                "background logit margin {:.4} below the {:.4} floor",
                signals.bg_logit_margin, rejection.min_bg_logit_margin
            ))
        } else if signals.known_energy < rejection.min_known_energy {
            Some(format!(
                "known-input energy {:.4} below the {:.4} floor",
                signals.known_energy, rejection.min_known_energy
            ))
        } else if signals.pos_proto_sim < rejection.min_pos_proto_sim {
            Some(format!(
                "positive prototype support {:.4} below the {:.4} floor",
                signals.pos_proto_sim, rejection.min_pos_proto_sim
            ))
        } else if signals.bg_proto_sim > rejection.max_bg_proto_sim {
            Some(format!(
                "background prototype similarity {:.4} above the {:.4} ceiling",
                signals.bg_proto_sim, rejection.max_bg_proto_sim
            ))
        } else {
            None
        };

        // Compact candidate-conditioned verification. Only a *veto* is allowed
        // here: the verifier can withdraw an acceptance the classifier and the
        // rejection combiner produced, never turn a rejection into an acceptance.
        // That keeps the measured FAR of the artifact from increasing silently.
        // High-confidence decisions are left to the measured classifier and
        // combiner; the verifier only audits the borderline band, exactly as the
        // production T3 tier does. A verifier that vetoed every acceptance would
        // trade most of the coverage for a FAR gain the combiner already buys.
        if reason.is_none()
            && apply_verifier
            && signals.top_prob
                < self
                    .semantic_verifier
                    .as_ref()
                    .map_or(0.0, |v| v.spec.veto_below_confidence)
        {
            if let Some(verifier) = &self.semantic_verifier {
                if let Some(description) = verifier.spec.descriptions.get(&signals.top_intent) {
                    let score = verifier.score(text, description);
                    if score < verifier.spec.accept_threshold {
                        reason = Some(format!(
                            "compact verifier score {score:.4} below the {:.4} threshold for `{}`",
                            verifier.spec.accept_threshold, signals.top_intent
                        ));
                    }
                }
            }
        }

        ArtifactDecision {
            accepted: reason.is_none(),
            intent: reason.is_none().then(|| signals.top_intent.clone()),
            confidence: signals.top_prob,
            calibrated: self.calibration.is_some(),
            rejection_reason: reason,
            signals,
            capabilities_used,
        }
    }

    /// Uncalibrated logits of every known class. Used to fit and refit
    /// temperature without rescoring the text.
    pub fn raw_known_logits(&self, text: &str) -> Vec<(String, f64)> {
        let logits = self.logits_and_query(text).logits;
        self.classifier
            .classes
            .iter()
            .enumerate()
            .filter(|(_, name)| !is_background_label(name))
            .map(|(idx, name)| (name.clone(), logits[idx]))
            .collect()
    }

    pub fn semantic_verifier(&self) -> Option<&CompactVerifier> {
        self.semantic_verifier.as_ref()
    }

    pub fn semantic_representation(&self) -> Option<&SemanticCompilerModel> {
        self.semantic_representation.as_ref()
    }

    /// Verify an arbitrary candidate description against the input. This is the
    /// dynamic-criteria path: descriptions need not be known class labels.
    pub fn verify_candidate(&self, text: &str, description: &str) -> Option<f64> {
        self.semantic_verifier
            .as_ref()
            .map(|verifier| verifier.score(text, description))
    }

    /// Calibrated probability of every known class, for metric computation
    /// (NLL, Brier) and conformal sets. Not used on the rejection hot path.
    pub fn class_probabilities(&self, text: &str) -> BTreeMap<String, f64> {
        let logits = self.logits_and_query(text).logits;
        let known: Vec<(usize, f64)> = self
            .classifier
            .classes
            .iter()
            .enumerate()
            .filter(|(_, name)| !is_background_label(name))
            .map(|(idx, _)| (idx, logits[idx]))
            .collect();
        let temperature = self
            .calibration
            .as_ref()
            .map(|c| c.temperature)
            .filter(|t| *t > 0.0)
            .unwrap_or(1.0);
        let probs = softmax(
            &known
                .iter()
                .map(|(_, z)| *z / temperature)
                .collect::<Vec<_>>(),
        );
        known
            .iter()
            .zip(probs.iter())
            .map(|((class, _), p)| (self.classifier.classes[*class].clone(), *p))
            .collect()
    }

    fn logits_and_query(&self, text: &str) -> Computed {
        let tokens = extract_sparse_tokens(text, &self.feature_schema.config);
        let total_tokens = tokens.len();
        let mut counts: HashMap<u32, f32> = HashMap::new();
        let mut matched = 0usize;
        for token in &tokens {
            if let Some(id) = self.vocab_index.get(token) {
                *counts.entry(*id).or_default() += 1.0;
                matched += 1;
            }
        }
        let mut query: Vec<(u32, f32)> = counts
            .into_iter()
            .map(|(id, tf)| {
                let tf_w = if self.feature_schema.config.sublinear_tf && tf > 0.0 {
                    1.0 + tf.ln()
                } else {
                    tf
                };
                let idf = if self.feature_schema.config.use_idf {
                    self.feature_schema.idf[id as usize]
                } else {
                    1.0
                };
                (id, tf_w * idf)
            })
            .collect();
        query.sort_by_key(|(id, _)| *id);
        let norm = query
            .iter()
            .map(|(_, w)| (*w as f64) * (*w as f64))
            .sum::<f64>()
            .sqrt();
        if norm > 1e-12 {
            for (_, weight) in &mut query {
                *weight = (*weight as f64 / norm) as f32;
            }
        }
        let support_density = if total_tokens == 0 {
            0.0
        } else {
            matched as f64 / total_tokens as f64
        };

        let classes = self.classifier.classes.len();
        let mut logits = vec![0f64; classes];
        for (id, weight) in &query {
            let feature = *id as usize;
            let scale = self.classifier.row_scales[feature] as f64;
            let base = feature * classes;
            for (class, logit) in logits.iter_mut().enumerate() {
                let q = self.quantized_weight(&self.classifier, base, class);
                *logit += (*weight as f64) * q * scale;
            }
        }
        for (class, bias) in self.classifier.bias.iter().enumerate() {
            logits[class] += *bias as f64;
        }
        let background_logit = self
            .classifier
            .classes
            .iter()
            .enumerate()
            .filter(|(_, name)| is_background_label(name))
            .map(|(class, _)| logits[class])
            .fold(f64::NEG_INFINITY, f64::max);
        let background_logit = if background_logit == f64::NEG_INFINITY {
            0.0
        } else {
            background_logit
        };
        Computed {
            query,
            logits,
            background_logit,
            matched,
            total_tokens,
            support_density,
        }
    }

    fn score(&self, text: &str) -> (Vec<(u32, f32)>, ArtifactSignals) {
        let computed = self.logits_and_query(text);
        let query = computed.query;
        let logits = computed.logits;
        let background_logit = computed.background_logit;
        let matched = computed.matched;
        let total_tokens = computed.total_tokens;
        let support_density = computed.support_density;
        let classes = self.classifier.classes.len();
        let known: Vec<(usize, f64)> = self
            .classifier
            .classes
            .iter()
            .enumerate()
            .filter(|(_, name)| !is_background_label(name))
            .map(|(class, _)| (class, logits[class]))
            .collect();
        let _ = classes;
        let known_logits: Vec<f64> = known.iter().map(|(_, z)| *z).collect();
        let energy = logsumexp(&known_logits);
        let temperature = self
            .calibration
            .as_ref()
            .map(|c| c.temperature)
            .filter(|t| *t > 0.0)
            .unwrap_or(1.0);
        let calibrated: Vec<f64> = known_logits.iter().map(|z| z / temperature).collect();
        let probs = softmax(&calibrated);
        let mut ranked: Vec<(usize, f64)> = known
            .iter()
            .zip(probs.iter())
            .map(|((class, _), p)| (*class, *p))
            .collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let top = ranked.first().copied().unwrap_or((0, 0.0));
        let second = ranked.get(1).copied().unwrap_or((top.0, 0.0));
        let top_intent = self.classifier.classes[top.0].clone();

        let background_prob = {
            let all: Vec<f64> = known_logits
                .iter()
                .copied()
                .chain(std::iter::once(background_logit))
                .map(|z| z / temperature)
                .collect();
            let p = softmax(&all);
            p.last().copied().unwrap_or(0.0)
        };

        let pos_proto_sim = self
            .positive_prototypes
            .iter()
            .find(|p| p.label == top_intent)
            .map(|p| p.similarity(&query))
            .unwrap_or(0.0);
        let bg_proto_sim = self
            .negative_prototypes
            .iter()
            .map(|p| p.similarity(&query))
            .fold(0.0f64, f64::max);

        (
            query,
            ArtifactSignals {
                top_intent,
                top_prob: top.1,
                second_prob: second.1,
                margin: (top.1 - second.1).max(0.0),
                background_prob,
                bg_logit: background_logit,
                bg_logit_margin: logits[top.0] - background_logit,
                known_energy: energy,
                pos_proto_sim,
                bg_proto_sim,
                support_density,
                matched_tokens: matched,
                total_tokens,
            },
        )
    }

    fn quantized_weight(&self, classifier: &ClassifierSection, base: usize, class: usize) -> f64 {
        match classifier.quant {
            Quantization::Int8 => classifier.weights[base + class] as i8 as f64,
            Quantization::Int4 => {
                let stride = classifier.classes.len().div_ceil(2);
                let row_base = (base / classifier.classes.len()) * stride;
                let byte = classifier.weights[row_base + (class >> 1)];
                let nibble = if class & 1 == 0 {
                    byte & 0x0F
                } else {
                    byte >> 4
                };
                (nibble as i32 - 8) as f64
            }
        }
    }

    /// Compact JSON view used by the artifact status endpoints.
    pub fn summary(&self) -> serde_json::Value {
        serde_json::json!({
            "artifact_id": self.provenance.artifact_id,
            "dataset_id": self.provenance.dataset_id,
            "format": "ALRKA1",
            "format_version": ARTIFACT_FORMAT_VERSION,
            "capabilities": self.capabilities.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
            "classes": self.classifier.classes.len(),
            "features": self.num_features(),
            "quantization": format!("{:?}", self.classifier.quant).to_lowercase(),
            "has_calibration": self.calibration.is_some(),
            "has_rejection": self.rejection.is_some(),
            "has_compact_verifier": self.semantic_verifier.is_some(),
            "has_semantic_representation": self.semantic_representation.is_some(),
            "rejection_profile": self.rejection.as_ref().map(|r| r.profile.clone()),
            "classifier_sha256": self.classifier_sha256(),
            "provenance": self.provenance,
        })
    }

    /// Approximate in-memory footprint in bytes for classifier weights, biases,
    /// row scales, prototype vectors, and optional attached compact verifier or
    /// compiled semantic representation.
    pub fn weight_ram_bytes(&self) -> usize {
        let proto_bytes: usize = self
            .positive_prototypes
            .iter()
            .chain(self.negative_prototypes.iter())
            .map(|p| p.features.len() * std::mem::size_of::<(u32, f32)>())
            .sum();
        let verifier_bytes = self
            .semantic_verifier
            .as_ref()
            .and_then(|v| v.to_section_bytes().ok())
            .map(|b| b.len())
            .unwrap_or(0);
        let semantic_repr_bytes = self
            .semantic_representation
            .as_ref()
            .map(|s| s.weight_ram_bytes())
            .unwrap_or(0);
        self.classifier.weights.len()
            + self.classifier.bias.len() * std::mem::size_of::<f32>()
            + self.classifier.row_scales.len() * std::mem::size_of::<f32>()
            + proto_bytes
            + verifier_bytes
            + semantic_repr_bytes
    }
}

pub struct Computed {
    query: Vec<(u32, f32)>,
    logits: Vec<f64>,
    background_logit: f64,
    matched: usize,
    total_tokens: usize,
    support_density: f64,
}

fn is_background_label(label: &str) -> bool {
    label == BG_LABEL || label.starts_with("__background___")
}

fn finite(name: &str, index: f64, value: f64) -> Result<()> {
    if !value.is_finite() {
        bail!("{name} at {index} is not finite");
    }
    Ok(())
}

fn softmax(values: &[f64]) -> Vec<f64> {
    if values.is_empty() {
        return Vec::new();
    }
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let exp: Vec<f64> = values.iter().map(|v| (v - max).exp()).collect();
    let sum: f64 = exp.iter().sum();
    if !sum.is_finite() || sum <= 0.0 {
        return vec![0.0; values.len()];
    }
    exp.into_iter().map(|v| v / sum).collect()
}

fn logsumexp(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    max + values.iter().map(|v| (v - max).exp()).sum::<f64>().ln()
}

pub fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    sha256_bytes(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn pack_json_and_blob<T: Serialize>(meta: &T, blob: &[u8]) -> Result<Vec<u8>> {
    let json = serde_json::to_vec(meta)?;
    if json.len() > u32::MAX as usize || blob.len() > u32::MAX as usize {
        bail!("section payload exceeds the 32-bit length fields");
    }
    let mut out = Vec::with_capacity(4 + json.len() + blob.len());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(blob);
    Ok(out)
}

fn unpack_json_and_blob<'a, T: Deserialize<'a>>(
    body: &'a [u8],
    what: &str,
) -> Result<(T, &'a [u8])> {
    if body.len() < 4 {
        bail!("{what} section is truncated");
    }
    let json_len = u32::from_le_bytes([body[0], body[1], body[2], body[3]]) as usize;
    if json_len == 0 || json_len + 4 > body.len() {
        bail!("{what} section declares an invalid metadata length");
    }
    let meta = serde_json::from_slice(&body[4..4 + json_len])
        .with_context(|| format!("{what} metadata is not valid JSON"))?;
    Ok((meta, &body[4 + json_len..]))
}

fn parse_json<T: for<'de> Deserialize<'de>>(body: &[u8], what: &str) -> Result<T> {
    serde_json::from_slice(body).with_context(|| format!("{what} section is not valid JSON"))
}

/// Build a closed-world unified artifact from an existing `ALRCS2` compressed
/// classifier. Rejection, calibration and historical provenance cannot be invented,
/// so they are recorded as missing components.
pub fn from_compressed_v2(
    src: &crate::compression_v2::CompressedSparseV2,
    dataset_id: &str,
    source_revision: &str,
    artifact_id: &str,
) -> Result<KnowledgeArtifact> {
    let (vocab, scales, rows) = src
        .export_dense_rows()
        .ok_or_else(|| anyhow::anyhow!(
            "ALRCS2 CSC storage cannot be migrated without dequantizing; re-compress as DenseRowInt8/Int4"
        ))?;
    let features = vocab.len();
    let classes = src.classes.clone();
    let classifier = ClassifierSection {
        quant: Quantization::Int8,
        classes,
        bias: src.bias.clone(),
        row_scales: scales,
        weights: rows.iter().map(|v| *v as u8).collect(),
    };
    let artifact = KnowledgeArtifact::new(
        [
            Capability::ClosedWorld,
            Capability::Choice,
            Capability::Compressed,
        ],
        FeatureSchema {
            config: src.config.clone(),
            vocab,
            idf: src.idf_values().to_vec(),
        },
        classifier,
        Vec::new(),
        Vec::new(),
        ArtifactOptions::default(),
        Provenance {
            artifact_id: artifact_id.to_string(),
            dataset_id: dataset_id.to_string(),
            source_revision: source_revision.to_string(),
            dataset_revision: "unknown".to_string(),
            created_at: now_iso8601(),
            pipeline: "migrated from ALRCS2".to_string(),
            train_rows: 0,
            calibration_rows: 0,
            validation_rows: 0,
            seeds: Vec::new(),
            missing_components: vec![
                "open_world rejection head".to_string(),
                "calibration".to_string(),
                "training provenance".to_string(),
            ],
            supersedes: None,
            migrated_from: Some("ALRCS2".to_string()),
        },
    );
    let _ = features;
    Ok(artifact)
}

/// Build a closed-world unified artifact from an `ALRCS1` compressed classifier.
pub fn from_compressed_v1(
    src: &crate::compression::CompressedSparseClassifier,
    dataset_id: &str,
    source_revision: &str,
    artifact_id: &str,
) -> Result<KnowledgeArtifact> {
    let (vocab, scales, rows) = src
        .export_dense_rows()
        .ok_or_else(|| anyhow::anyhow!("ALRCS1 storage could not be expanded"))?;
    let classifier = ClassifierSection {
        quant: Quantization::Int8,
        classes: src.classes.clone(),
        bias: src.bias.clone(),
        row_scales: scales,
        weights: rows.iter().map(|v| *v as u8).collect(),
    };
    let (config, idf) = feature_schema_from_vectorizer(&src.vectorizer, &vocab);
    Ok(KnowledgeArtifact::new(
        [
            Capability::ClosedWorld,
            Capability::Choice,
            Capability::Compressed,
        ],
        FeatureSchema { config, vocab, idf },
        classifier,
        Vec::new(),
        Vec::new(),
        ArtifactOptions::default(),
        Provenance {
            artifact_id: artifact_id.to_string(),
            dataset_id: dataset_id.to_string(),
            source_revision: source_revision.to_string(),
            dataset_revision: "unknown".to_string(),
            created_at: now_iso8601(),
            pipeline: "migrated from ALRCS1".to_string(),
            train_rows: 0,
            calibration_rows: 0,
            validation_rows: 0,
            seeds: Vec::new(),
            missing_components: vec![
                "open_world rejection head".to_string(),
                "calibration".to_string(),
                "training provenance".to_string(),
            ],
            supersedes: None,
            migrated_from: Some("ALRCS1".to_string()),
        },
    ))
}

fn feature_schema_from_vectorizer(
    vectorizer: &SparseVectorizer,
    vocab: &[String],
) -> (SparseFeatureConfig, Vec<f32>) {
    let mut idf = Vec::with_capacity(vocab.len());
    for token in vocab {
        let weight = vectorizer
            .vocab
            .get(token)
            .map(|idx| vectorizer.idf[*idx])
            .unwrap_or(1.0);
        idf.push(weight);
    }
    (vectorizer.config.clone(), idf)
}

pub fn now_iso8601() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    format!("unix:{}", now.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feature ids for the words used by the fixtures, built with the real tokenizer.
    fn fixture_vocab() -> Vec<String> {
        let config = SparseFeatureConfig::default();
        let mut vocab: Vec<String> = Vec::new();
        for text in ["refund", "card", "hello"] {
            for token in extract_sparse_tokens(text, &config) {
                if !vocab.contains(&token) {
                    vocab.push(token);
                }
            }
        }
        vocab
    }

    fn token_id(vocab: &[String], word: &str) -> u32 {
        let config = SparseFeatureConfig::default();
        let tokens = extract_sparse_tokens(word, &config);
        vocab.iter().position(|t| tokens.contains(t)).unwrap_or(0) as u32
    }

    fn schema() -> FeatureSchema {
        let vocab = fixture_vocab();
        let features = vocab.len();
        FeatureSchema {
            config: SparseFeatureConfig::default(),
            vocab,
            idf: vec![1.0; features],
        }
    }

    fn classifier() -> ClassifierSection {
        let vocab = fixture_vocab();
        let features = vocab.len();
        let refund = token_id(&vocab, "refund") as usize;
        let card = token_id(&vocab, "card") as usize;
        let hello = token_id(&vocab, "hello") as usize;
        let mut weights = vec![0u8; features * 3];
        weights[refund * 3] = 120;
        weights[card * 3 + 1] = 120;
        weights[hello * 3 + 2] = 110;
        ClassifierSection {
            quant: Quantization::Int8,
            classes: vec![
                "refund".to_string(),
                "card".to_string(),
                BG_LABEL.to_string(),
            ],
            bias: vec![0.1, 0.0, 0.0],
            row_scales: vec![0.01; features],
            weights,
        }
    }

    fn prototype(label: &str, id: u32) -> Prototype {
        Prototype {
            label: label.to_string(),
            features: vec![(id, 1.0)],
        }
    }

    fn provenance(id: &str) -> Provenance {
        Provenance {
            artifact_id: id.to_string(),
            dataset_id: "unit".to_string(),
            source_revision: "test".to_string(),
            dataset_revision: "test".to_string(),
            created_at: "test".to_string(),
            pipeline: "unit".to_string(),
            train_rows: 3,
            calibration_rows: 3,
            validation_rows: 3,
            seeds: vec![7],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        }
    }

    fn closed_world() -> KnowledgeArtifact {
        KnowledgeArtifact::new(
            [
                Capability::ClosedWorld,
                Capability::Choice,
                Capability::Compressed,
            ],
            schema(),
            classifier(),
            Vec::new(),
            Vec::new(),
            ArtifactOptions::default(),
            provenance("cw"),
        )
    }

    fn open_world() -> KnowledgeArtifact {
        let mut artifact = closed_world();
        artifact.capabilities = [
            Capability::ClosedWorld,
            Capability::Choice,
            Capability::OpenWorld,
            Capability::Compressed,
        ]
        .into_iter()
        .collect();
        let vocab = fixture_vocab();
        artifact.positive_prototypes = vec![
            prototype("refund", token_id(&vocab, "refund")),
            prototype("card", token_id(&vocab, "card")),
        ];
        artifact.negative_prototypes = vec![prototype("__background__", token_id(&vocab, "hello"))];
        artifact.background = Some(BackgroundHead {
            label: BG_LABEL.to_string(),
            energy_mean_known: -2.0,
            energy_std_known: 0.5,
            calibrated_far_on_calibration: 0.02,
            positive_rows: 10,
            negative_rows: 10,
        });
        artifact.rejection = Some(RejectionConfig {
            profile: "open_world".to_string(),
            min_top_prob: 0.4,
            min_bg_logit_margin: 0.0,
            min_pos_proto_sim: 0.2,
            max_bg_proto_sim: 0.9,
            min_known_energy: -10.0,
            per_class_min_prob: BTreeMap::new(),
            combiner: None,
            min_combined: 0.0,
            fitted_on: "unit".to_string(),
        });
        artifact
    }

    #[test]
    fn roundtrip_is_deterministic_and_preserves_signals() {
        let artifact = open_world();
        let first = artifact.to_bytes().unwrap();
        let second = artifact.to_bytes().unwrap();
        assert_eq!(first, second, "serialization must be deterministic");
        let loaded = KnowledgeArtifact::from_bytes(&first).unwrap();
        assert_eq!(loaded.capabilities, artifact.capabilities);
        assert_eq!(loaded.classifier.classes, artifact.classifier.classes);
        assert_eq!(
            loaded.classifier_sha256(),
            artifact.classifier_sha256(),
            "classifier digest must survive a roundtrip"
        );
        let d = loaded.decide("refund");
        assert!(d.accepted, "{d:?}");
        assert_eq!(d.intent.as_deref(), Some("refund"));
    }

    #[test]
    fn compact_verifier_only_audits_borderline_acceptances() {
        use crate::compact_verifier::{CompactVerifier, LabelledPair, VerifierTrainConfig};

        let mut artifact = open_world();
        let mut verifier = CompactVerifier::train(
            &[
                LabelledPair {
                    query: "refund".to_string(),
                    candidate: "refund".to_string(),
                    positive: true,
                },
                LabelledPair {
                    query: "hello".to_string(),
                    candidate: "refund".to_string(),
                    positive: false,
                },
            ],
            &VerifierTrainConfig::default(),
        )
        .unwrap();
        verifier
            .spec
            .descriptions
            .insert("refund".to_string(), "refund".to_string());
        verifier.spec.accept_threshold = 0.99;
        verifier.spec.veto_below_confidence = 0.0;
        artifact.semantic_verifier = Some(verifier);
        artifact
            .capabilities
            .insert(Capability::CompactVerification);

        assert!(
            artifact.decide("refund").accepted,
            "a confident acceptance must not be re-litigated by the verifier"
        );

        let mut audited = artifact.clone();
        audited
            .semantic_verifier
            .as_mut()
            .unwrap()
            .spec
            .veto_below_confidence = 1.0;
        assert!(
            !audited.decide("refund").accepted,
            "inside the audit band the verifier can veto"
        );
        assert!(
            audited.decide_base("refund").accepted,
            "the cascade's T2 path must not apply the verifier"
        );
    }

    #[test]
    fn tampered_weight_fails_integrity() {
        let mut bytes = open_world().to_bytes().unwrap();
        let index = bytes.len() / 2;
        bytes[index] ^= 0xFF;
        let err = KnowledgeArtifact::from_bytes(&bytes)
            .unwrap_err()
            .to_string();
        assert!(err.contains("integrity"), "{err}");
    }

    #[test]
    fn truncated_artifact_is_rejected() {
        let bytes = open_world().to_bytes().unwrap();
        for cut in [8usize, 31, 40, bytes.len() / 2, bytes.len() - 1] {
            assert!(
                KnowledgeArtifact::from_bytes(&bytes[..cut]).is_err(),
                "cut {cut}"
            );
        }
    }

    #[test]
    fn duplicate_and_unknown_sections_are_rejected() {
        let bytes = open_world().to_bytes().unwrap();
        // Duplicate a section id; identifiers must be strictly ascending.
        let mut copy = bytes.clone();
        copy[32..34].copy_from_slice(&2u16.to_le_bytes());
        assert!(KnowledgeArtifact::from_bytes(&copy).is_err());

        // A section id that this version does not define.
        let mut copy = bytes.clone();
        copy[32..34].copy_from_slice(&999u16.to_le_bytes());
        assert!(KnowledgeArtifact::from_bytes(&copy).is_err());
    }

    #[test]
    fn overlapping_sections_are_rejected() {
        let mut bytes = open_world().to_bytes().unwrap();
        // Point the second entry at the first entry's offset.
        let first_offset = u32::from_le_bytes([bytes[36], bytes[37], bytes[38], bytes[39]]);
        let second = HEADER_BYTES + SECTION_ENTRY_BYTES;
        bytes[second + 4..second + 8].copy_from_slice(&first_offset.to_le_bytes());
        assert!(KnowledgeArtifact::from_bytes(&bytes).is_err());
    }

    #[test]
    fn open_world_without_rejection_is_refused() {
        let mut artifact = closed_world();
        artifact.capabilities.insert(Capability::OpenWorld);
        let err = artifact.validate().unwrap_err().to_string();
        assert!(err.contains("background"), "{err}");
        assert!(artifact.to_bytes().is_err());
    }

    #[test]
    fn calibrated_without_calibration_or_with_foreign_digest_is_refused() {
        let mut artifact = closed_world();
        artifact.capabilities.insert(Capability::Calibrated);
        assert!(artifact.validate().is_err());

        artifact.calibration = Some(ArtifactCalibration {
            method: "temperature".to_string(),
            temperature: 1.1,
            ece: 0.02,
            brier: 0.1,
            nll: 0.2,
            samples: 100,
            fitted_on: "cal".to_string(),
            classifier_sha256: "00".repeat(32),
        });
        let err = artifact.validate().unwrap_err().to_string();
        assert!(err.contains("bound to classifier"), "{err}");
    }

    #[test]
    fn non_finite_parameters_are_rejected() {
        let mut artifact = closed_world();
        artifact.classifier.bias[0] = f32::NAN;
        assert!(artifact.validate().is_err());
        artifact.classifier.bias[0] = 0.0;
        artifact.classifier.row_scales[0] = f32::INFINITY;
        assert!(artifact.validate().is_err());
    }

    #[test]
    fn closed_world_profile_accepts_deliberately() {
        let artifact = closed_world();
        let d = artifact.decide("completely unrelated text");
        assert!(d.accepted, "closed-world mode must not pretend to reject");
        assert!(!d.calibrated);
    }

    #[test]
    fn open_world_rejects_unrelated_input() {
        let artifact = open_world();
        let related = artifact.decide("refund");
        assert!(related.accepted, "{related:?}");
        let unrelated = artifact.decide("the weather in Lisbon is pleasant today");
        assert!(!unrelated.accepted, "{unrelated:?}");
        assert!(unrelated.rejection_reason.is_some());
    }

    #[test]
    fn int4_classifier_roundtrips_and_scores() {
        let mut artifact = open_world();
        let classes = artifact.classifier.classes.len();
        let features = artifact.num_features();
        artifact.classifier.quant = Quantization::Int4;
        artifact.classifier.weights = vec![0x88; features * classes.div_ceil(2)];
        artifact.classifier.row_scales = vec![0.05; features];
        let bytes = artifact.to_bytes().unwrap();
        let loaded = KnowledgeArtifact::from_bytes(&bytes).unwrap();
        assert_eq!(loaded.classifier.quant, Quantization::Int4);
        let d = loaded.decide("refund");
        assert!(d.signals.top_prob.is_finite());
    }

    #[test]
    fn calibration_digest_binds_the_artifact() {
        let mut artifact = open_world();
        artifact.capabilities.insert(Capability::Calibrated);
        artifact.calibration = Some(ArtifactCalibration {
            method: "temperature".to_string(),
            temperature: 0.9,
            ece: 0.01,
            brier: 0.1,
            nll: 0.2,
            samples: 50,
            fitted_on: "unit".to_string(),
            classifier_sha256: artifact.classifier_sha256(),
        });
        let bytes = artifact.to_bytes().unwrap();
        let loaded = KnowledgeArtifact::from_bytes(&bytes).unwrap();
        assert!(loaded.classification_applied("refund"));
    }

    impl KnowledgeArtifact {
        fn classification_applied(&self, text: &str) -> bool {
            self.decide(text).calibrated
        }
    }
}
