//! Persistent, governed CPU-only continual semantic learning (`ALR V9.7`).
//!
//! Turns frozen-backbone non-parametric prototype adaptation into a persistent,
//! bounded-memory, governance-enforced continual learning lifecycle bound to:
//! `(tenant, domain, capability, encoder_digest)`.
//!
//! Safety and governance properties:
//! * Pure-Rust CPU execution only (zero GPU/ONNX/PyTorch dependencies).
//! * Explicit separation between `Train` and held-out `Validation` partitions.
//! * Contradictory labels quarantine the observation instead of corrupting
//!   active prototypes.
//! * Distinct proposer vs validator authority before promotion to `Active`.
//! * Integrity-sealed snapshots (`bank_sha256`) persisted atomically and
//!   reloaded cleanly across restarts, with atomic `rollback` and `revoke`.
//! * Probabilistic decisions never authorize actions (`action_authorized == false`)
//!   and never override negated-command / prompt-injection structural guards.

use crate::intent_representation::{extract_intent_representation, IntentPolarity};
use crate::knowledge_artifact::sha256_hex;
use crate::learning::{Partition, BACKGROUND_LABEL};
use crate::semantic_compiler::{
    SemanticChoiceOutcome, SemanticCompilerModel, SemanticScoredCandidate, NUM_PAIRWISE_FEATURES,
};
use crate::semantic_v95::decide_v95_choice;
use crate::teacher::SupervisionSource;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const CONTINUAL_SEMANTIC_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContinualMechanism {
    /// Zero-shot frozen backbone only (`L0`).
    FrozenZeroShot,
    /// Single normalized centroid per label blended with description vector (`L1`/`L2`).
    CentroidEma,
    /// Multi-prototype angularly diverse memory (`M` sub-prototypes per label) (`L3`).
    MultiPrototype,
    /// Multi-prototype + explicit hard-negative / conflict repulsion + OOD gate (`L4`..`L7`).
    MultiPrototypeHardNeg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContinualAdapterState {
    Candidate,
    Shadow,
    Validated,
    Active,
    RolledBack,
    Revoked,
}

impl ContinualAdapterState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Candidate => "candidate",
            Self::Shadow => "shadow",
            Self::Validated => "validated",
            Self::Active => "active",
            Self::RolledBack => "rolled_back",
            Self::Revoked => "revoked",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticAdapterConfig {
    pub mechanism: ContinualMechanism,
    pub max_labels: usize,
    pub max_prototypes_per_label: usize,
    pub max_neg_prototypes_per_label: usize,
    pub max_memory_bytes: usize,
    pub max_observations: usize,
    pub diversity_cos_threshold: f32,
    pub reliability_prior_k: f64,
    pub proto_logit_weight: f64,
    pub hard_neg_penalty: f64,
    pub proto_accept_floor: f64,
    pub min_margin_floor: f64,
    pub validation_every: u64,
}

impl Default for SemanticAdapterConfig {
    fn default() -> Self {
        Self {
            mechanism: ContinualMechanism::MultiPrototypeHardNeg,
            max_labels: 512,
            max_prototypes_per_label: 4,
            max_neg_prototypes_per_label: 4,
            max_memory_bytes: 4 * 1024 * 1024,
            max_observations: 10_000,
            diversity_cos_threshold: 0.88,
            reliability_prior_k: 2.0,
            proto_logit_weight: 3.4,
            hard_neg_penalty: 1.65,
            proto_accept_floor: 0.58,
            min_margin_floor: 0.055,
            validation_every: 5,
        }
    }
}

/// Input record parameters for `ContinualSemanticStore::ingest_observation`.
#[derive(Debug, Clone, Copy)]
pub struct SemanticObservationInput<'a> {
    pub domain: &'a str,
    pub text: &'a str,
    pub label: Option<&'a str>,
    pub wrong_label: Option<&'a str>,
    pub source: SupervisionSource,
    pub actor: &'a str,
    pub explicit_partition: Option<Partition>,
    pub persist_preview: bool,
}

/// Validation parameters for `ContinualSemanticStore::validate_candidate`.
#[derive(Debug, Clone, Copy)]
pub struct SemanticValidationRequest<'a> {
    pub domain: &'a str,
    pub adapter_id: &'a str,
    pub validator: &'a str,
    pub candidate_descs: &'a [(String, String)],
    pub heldout_ood: &'a [String],
    pub min_accuracy: f64,
    pub max_ood_far: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticObservationRecord {
    pub obs_id: String,
    pub domain: String,
    pub encoder_digest: String,
    pub text_sha256: String,
    /// Masked/optional raw text when retention permits; inference persistence works
    /// strictly from `vec` even when text retention is off.
    pub text_preview: Option<String>,
    pub label: Option<String>,
    pub wrong_label: Option<String>,
    pub source: SupervisionSource,
    pub actor: String,
    pub partition: Partition,
    pub quarantined: bool,
    pub quarantine_reason: Option<String>,
    pub contradictions: Vec<String>,
    pub vec: Vec<f32>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticLabelMemory {
    pub label: String,
    pub support_count: usize,
    pub neg_count: usize,
    pub centroid: Vec<f32>,
    pub sub_prototypes: Vec<Vec<f32>>,
    pub hard_negatives: Vec<Vec<f32>>,
}

impl SemanticLabelMemory {
    pub fn estimated_bytes(&self) -> usize {
        self.label.len()
            + (self.centroid.len()
                + self.sub_prototypes.iter().map(Vec::len).sum::<usize>()
                + self.hard_negatives.iter().map(Vec::len).sum::<usize>())
                * std::mem::size_of::<f32>()
            + 64
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdapterValidationEvidence {
    pub validator: String,
    pub evaluated_at: String,
    pub samples: usize,
    pub accuracy: f64,
    pub coverage: f64,
    pub selective_accuracy: f64,
    pub ood_far: f64,
    pub passed: bool,
    pub evidence_digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticAdapterBank {
    pub adapter_id: String,
    pub tenant: String,
    pub domain: String,
    pub capability: String,
    pub encoder_digest: String,
    pub mechanism: ContinualMechanism,
    pub generation: u64,
    pub proposer: String,
    pub state: ContinualAdapterState,
    pub created_at: String,
    pub updated_at: String,
    pub train_samples: usize,
    pub hard_neg_samples: usize,
    pub validation_evidence: Option<AdapterValidationEvidence>,
    pub entries: BTreeMap<String, SemanticLabelMemory>,
    pub ood_negatives: Vec<Vec<f32>>,
    pub bank_sha256: String,
}

impl SemanticAdapterBank {
    pub fn compute_digest(&self) -> Result<String> {
        let mut h = Sha256::new();
        let push_str = |h: &mut Sha256, s: &str| {
            h.update((s.len() as u64).to_le_bytes());
            h.update(s.as_bytes());
        };
        let push_f32_q = |h: &mut Sha256, x: f32| {
            let q = (f64::from(x) * 1_000_000.0).round() as i64;
            h.update(q.to_le_bytes());
        };
        let push_f64_q = |h: &mut Sha256, x: f64| {
            let q = (x * 1_000_000_000.0).round() as i64;
            h.update(q.to_le_bytes());
        };

        push_str(&mut h, &self.adapter_id);
        push_str(&mut h, &self.tenant);
        push_str(&mut h, &self.domain);
        push_str(&mut h, &self.capability);
        push_str(&mut h, &self.encoder_digest);
        let mech_bytes = serde_json::to_vec(&self.mechanism)?;
        h.update((mech_bytes.len() as u64).to_le_bytes());
        h.update(&mech_bytes);
        h.update(self.generation.to_le_bytes());
        push_str(&mut h, &self.proposer);
        push_str(&mut h, self.state.as_str());
        push_str(&mut h, &self.created_at);
        push_str(&mut h, &self.updated_at);
        h.update((self.train_samples as u64).to_le_bytes());
        h.update((self.hard_neg_samples as u64).to_le_bytes());
        match &self.validation_evidence {
            None => h.update([0u8]),
            Some(ev) => {
                h.update([1u8]);
                push_str(&mut h, &ev.validator);
                push_str(&mut h, &ev.evaluated_at);
                h.update((ev.samples as u64).to_le_bytes());
                push_f64_q(&mut h, ev.accuracy);
                push_f64_q(&mut h, ev.coverage);
                push_f64_q(&mut h, ev.selective_accuracy);
                push_f64_q(&mut h, ev.ood_far);
                h.update([u8::from(ev.passed)]);
                push_str(&mut h, &ev.evidence_digest);
            }
        }
        h.update((self.entries.len() as u64).to_le_bytes());
        for (lbl, mem) in &self.entries {
            push_str(&mut h, lbl);
            push_str(&mut h, &mem.label);
            h.update((mem.support_count as u64).to_le_bytes());
            h.update((mem.neg_count as u64).to_le_bytes());
            h.update((mem.centroid.len() as u64).to_le_bytes());
            for &x in &mem.centroid {
                push_f32_q(&mut h, x);
            }
            h.update((mem.sub_prototypes.len() as u64).to_le_bytes());
            for p in &mem.sub_prototypes {
                h.update((p.len() as u64).to_le_bytes());
                for &x in p {
                    push_f32_q(&mut h, x);
                }
            }
            h.update((mem.hard_negatives.len() as u64).to_le_bytes());
            for n in &mem.hard_negatives {
                h.update((n.len() as u64).to_le_bytes());
                for &x in n {
                    push_f32_q(&mut h, x);
                }
            }
        }
        h.update((self.ood_negatives.len() as u64).to_le_bytes());
        for v in &self.ood_negatives {
            h.update((v.len() as u64).to_le_bytes());
            for &x in v {
                push_f32_q(&mut h, x);
            }
        }
        Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }

    pub fn seal(&mut self) -> Result<()> {
        self.bank_sha256 = self.compute_digest()?;
        Ok(())
    }

    pub fn verify_integrity(&self) -> Result<()> {
        let actual = self.compute_digest()?;
        if actual != self.bank_sha256 {
            bail!(
                "continual semantic adapter integrity mismatch (expected {}, got {actual})",
                self.bank_sha256
            );
        }
        Ok(())
    }

    pub fn estimated_bytes(&self) -> usize {
        self.entries
            .values()
            .map(SemanticLabelMemory::estimated_bytes)
            .sum::<usize>()
            + self.ood_negatives.iter().map(Vec::len).sum::<usize>() * 4
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContinualAuditEntry {
    pub at: String,
    pub action: String,
    pub actor: String,
    pub domain: String,
    pub subject: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedContinualState {
    version: u32,
    tenant: String,
    generation: u64,
    sequence: u64,
    observations: Vec<SemanticObservationRecord>,
    /// Candidate/validated adapters staged before promotion (`domain -> Vec<Bank>`).
    candidates: BTreeMap<String, Vec<SemanticAdapterBank>>,
    /// Active promoted adapter per domain (`domain -> Bank`).
    active: BTreeMap<String, SemanticAdapterBank>,
    /// Prior active adapter per domain for atomic rollback (`domain -> Bank`).
    previous_active: BTreeMap<String, SemanticAdapterBank>,
    /// Revoked bank SHA-256 digests (`bank_sha256` -> reason).
    revoked_digests: BTreeMap<String, String>,
    ledger: Vec<ContinualAuditEntry>,
}

impl PersistedContinualState {
    fn empty(tenant: &str) -> Self {
        Self {
            version: CONTINUAL_SEMANTIC_VERSION,
            tenant: tenant.to_string(),
            generation: 0,
            sequence: 0,
            observations: Vec::new(),
            candidates: BTreeMap::new(),
            active: BTreeMap::new(),
            previous_active: BTreeMap::new(),
            revoked_digests: BTreeMap::new(),
            ledger: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ContinualDecisionOutcome {
    pub choice: Option<String>,
    pub abstained: bool,
    pub reason: String,
    pub confidence: f64,
    pub margin: f64,
    pub missing_candidate: bool,
    pub ambiguous: bool,
    pub adapted: bool,
    pub adapter_id: Option<String>,
    pub adapter_generation: u64,
    pub base_choice: Option<String>,
    pub base_abstained: bool,
    pub matched_proto_cos: f64,
    pub hard_neg_penalty_applied: f64,
    pub ranking: Vec<SemanticScoredCandidate>,
    pub action_authorized: bool,
}

fn now_iso8601() -> String {
    crate::knowledge_artifact::now_iso8601()
}

fn cosine_f32(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0_f32;
    let mut na = 0.0_f32;
    let mut nb = 0.0_f32;
    for (&x, &y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let d = (na.sqrt() * nb.sqrt()).max(1e-8);
    (dot / d).clamp(-1.0, 1.0)
}

fn l2_normalize_vec(v: &mut [f32]) {
    let n = v.iter().map(|&x| x * x).sum::<f32>().sqrt();
    if n > 1e-8 {
        for x in v.iter_mut() {
            *x /= n;
        }
    }
}

pub fn encoder_digest_of(model: &SemanticCompilerModel) -> String {
    let mut h = Sha256::new();
    h.update(
        format!(
            "repr_v={}|flavor={:?}|dim={}|trained_on={}|vq={}|sq={}",
            model.spec.repr_version,
            model.spec.flavor,
            model.spec.dim,
            model.spec.provenance.trained_on,
            model.vocab_q.len(),
            model.subword_q.len(),
        )
        .as_bytes(),
    );
    // Include deterministic slices of trained parameters so distinct weights/seeds never alias.
    for &b in model.vocab_q.iter().take(256) {
        h.update([b as u8]);
    }
    for &b in model.subword_q.iter().take(256) {
        h.update([b as u8]);
    }
    for &w in model.spec.head_weights.iter().take(32) {
        h.update(w.to_bits().to_le_bytes());
    }
    if let Some(v) = &model.spec.v95 {
        h.update(
            format!(
                "|v95={}:{}:{}:{}:{}:{}:{}",
                v.schema,
                v.model_tag,
                v.dim,
                v.tok_dim,
                v.cross_dim,
                v.sp_pieces.len(),
                v.layers.len()
            )
            .as_bytes(),
        );
        for &b in v.sent_proj.data.iter().take(256) {
            h.update([b as u8]);
        }
        for &b in v.tok_proj.data.iter().take(128) {
            h.update([b as u8]);
        }
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub fn encode_query_vec_cpu(model: &SemanticCompilerModel, text: &str) -> Vec<f32> {
    if model.spec.v95.is_some() {
        let (raw, cent) = encode_candidate_centered_vec(model, text);
        cent.unwrap_or(raw)
    } else {
        model.encode_pooled_query(text)
    }
}

fn encode_candidate_centered_vec(
    model: &SemanticCompilerModel,
    text: &str,
) -> (Vec<f32>, Option<Vec<f32>>) {
    if let Some(v95) = &model.spec.v95 {
        let enc = v95.encode_text_cached(model, text);
        let raw = enc.sent_vec.to_vec();
        let cent = v95.v96.as_ref().map(|g| {
            let mut d: Vec<f32> = raw
                .iter()
                .zip(g.sent_mean.iter())
                .map(|(&x, &m)| x - m)
                .collect();
            l2_normalize_vec(&mut d);
            d
        });
        (raw, cent)
    } else {
        (model.encode_pooled_candidate(text), None)
    }
}

pub struct ContinualSemanticStore {
    root: PathBuf,
    tenant: String,
    config: SemanticAdapterConfig,
    state: parking_lot::RwLock<PersistedContinualState>,
    access: parking_lot::Mutex<()>,
}

impl ContinualSemanticStore {
    pub fn open(
        root: impl AsRef<Path>,
        tenant: &str,
        config: SemanticAdapterConfig,
    ) -> Result<Self> {
        let tenant = tenant.trim();
        if tenant.is_empty() {
            bail!("tenant must not be empty");
        }
        let dir = root.as_ref().join("semantic_continual").join(tenant);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("state.json");
        let mut state: PersistedContinualState = if path.exists() {
            let raw = std::fs::read(&path)?;
            let parsed: PersistedContinualState = serde_json::from_slice(&raw)?;
            if parsed.version != CONTINUAL_SEMANTIC_VERSION {
                bail!(
                    "unsupported continual semantic store version {}",
                    parsed.version
                );
            }
            for bank in parsed.active.values() {
                bank.verify_integrity()?;
                if bank.tenant != tenant {
                    bail!("tenant mismatch in persisted semantic adapter");
                }
            }
            parsed
        } else {
            PersistedContinualState::empty(tenant)
        };
        state.tenant = tenant.to_string();
        Ok(Self {
            root: dir,
            tenant: tenant.to_string(),
            config,
            state: parking_lot::RwLock::new(state),
            access: parking_lot::Mutex::new(()),
        })
    }

    pub fn config(&self) -> &SemanticAdapterConfig {
        &self.config
    }

    fn persist(&self) -> Result<()> {
        let snap = self.state.read().clone();
        let bytes = serde_json::to_vec(&snap)?;
        crate::durable::write_atomic(&self.root.join("state.json"), &bytes)?;
        Ok(())
    }

    fn append_audit(&self, action: &str, actor: &str, domain: &str, subject: &str, detail: &str) {
        let entry = ContinualAuditEntry {
            at: now_iso8601(),
            action: action.to_string(),
            actor: actor.to_string(),
            domain: domain.to_string(),
            subject: subject.to_string(),
            detail: detail.to_string(),
        };
        if let Ok(line) = serde_json::to_string(&entry) {
            let _ = crate::durable::append_line(&self.root.join("audit.jsonl"), &line);
        }
        let mut st = self.state.write();
        st.ledger.push(entry);
        if st.ledger.len() > 1000 {
            let d = st.ledger.len() - 1000;
            st.ledger.drain(0..d);
        }
    }

    fn partition_for(&self, domain: &str, text_sha: &str) -> Partition {
        let dig = sha256_hex(format!("v97|{}|{}|{}", self.tenant, domain, text_sha).as_bytes());
        let bucket = u64::from_str_radix(&dig[..8], 16).unwrap_or(0);
        if bucket.is_multiple_of(self.config.validation_every.max(2)) {
            Partition::Validation
        } else {
            Partition::Train
        }
    }

    /// Record a verified or teacher-supervised observation for continual adaptation.
    /// Contradictory labels quarantine cleanly rather than silently overwriting history.
    pub fn ingest_observation(
        &self,
        model: &SemanticCompilerModel,
        input: SemanticObservationInput<'_>,
    ) -> Result<(String, Partition, bool)> {
        let SemanticObservationInput {
            domain,
            text,
            label,
            wrong_label,
            source,
            actor,
            explicit_partition,
            persist_preview,
        } = input;
        let _guard = self.access.lock();
        let domain = domain.trim();
        let norm_text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if domain.is_empty() || norm_text.is_empty() {
            bail!("domain and non-empty text are required");
        }
        if !source.is_trainable() {
            bail!("unverified observations cannot enter continual semantic memory");
        }
        let enc_digest = encoder_digest_of(model);
        let text_sha = sha256_hex(norm_text.to_ascii_lowercase().as_bytes());
        let vec = encode_query_vec_cpu(model, &norm_text);

        let mut st = self.state.write();
        if let Some(pos) = st.observations.iter().position(|o| {
            o.domain == domain && o.text_sha256 == text_sha && o.encoder_digest == enc_digest
        }) {
            let existing = &mut st.observations[pos];
            if let (Some(prev), Some(new_l)) = (existing.label.clone(), label) {
                if prev != new_l {
                    if source.rank() > existing.source.rank() && wrong_label.is_some() {
                        // Explicit higher-authority correction: demote previous wrong label to hard negative & update.
                        let new_owned = new_l.to_string();
                        existing.wrong_label = Some(prev.clone());
                        existing.label = Some(new_owned.clone());
                        existing.source = source;
                        existing.actor = actor.to_string();
                        existing.quarantined = false;
                        existing.quarantine_reason = None;
                        let oid = existing.obs_id.clone();
                        let part = existing.partition;
                        drop(st);
                        self.append_audit(
                            "correction",
                            actor,
                            domain,
                            &oid,
                            &format!("{prev}->{new_owned}"),
                        );
                        self.persist()?;
                        return Ok((oid, part, false));
                    }
                    // Unresolved disagreement -> quarantine strictly.
                    let new_owned = new_l.to_string();
                    existing.quarantined = true;
                    existing.quarantine_reason =
                        Some(format!("conflicting label `{new_owned}` vs `{prev}`"));
                    existing.contradictions.push(format!("{actor}:{new_owned}"));
                    let oid = existing.obs_id.clone();
                    let part = existing.partition;
                    drop(st);
                    self.append_audit(
                        "quarantine_conflict",
                        actor,
                        domain,
                        &oid,
                        &format!("{prev} vs {new_owned}"),
                    );
                    self.persist()?;
                    return Ok((oid, part, true));
                } else if existing.quarantined && source.rank() > existing.source.rank() {
                    if let Some(wl) = wrong_label {
                        existing.wrong_label = Some(wl.to_string());
                    }
                    existing.source = source;
                    existing.actor = actor.to_string();
                    existing.quarantined = false;
                    existing.quarantine_reason = None;
                    let oid = existing.obs_id.clone();
                    let part = existing.partition;
                    drop(st);
                    self.append_audit(
                        "quarantine_resolved",
                        actor,
                        domain,
                        &oid,
                        &format!("confirmed={prev}"),
                    );
                    self.persist()?;
                    return Ok((oid, part, false));
                }
            }
            return Ok((
                existing.obs_id.clone(),
                existing.partition,
                existing.quarantined,
            ));
        }

        st.sequence += 1;
        let seq = st.sequence;
        let part = explicit_partition.unwrap_or_else(|| self.partition_for(domain, &text_sha));
        let oid = format!(
            "semobs-{}",
            &sha256_hex(format!("{}|{}|{}|{}", self.tenant, domain, text_sha, seq).as_bytes())
                [..16]
        );
        let rec = SemanticObservationRecord {
            obs_id: oid.clone(),
            domain: domain.to_string(),
            encoder_digest: enc_digest,
            text_sha256: text_sha,
            text_preview: persist_preview.then_some(norm_text),
            label: label.map(str::to_string),
            wrong_label: wrong_label.map(str::to_string),
            source,
            actor: actor.to_string(),
            partition: part,
            quarantined: false,
            quarantine_reason: None,
            contradictions: Vec::new(),
            vec,
            created_at: now_iso8601(),
        };
        st.observations.push(rec);
        while st.observations.len() > self.config.max_observations {
            st.observations.remove(0);
        }
        drop(st);
        self.append_audit(
            "ingest",
            actor,
            domain,
            &oid,
            &format!("label={} part={}", label.unwrap_or("none"), part.as_str()),
        );
        self.persist()?;
        Ok((oid, part, false))
    }

    /// Compile non-quarantined `Train` observations into a shadow adapter bank bound
    /// strictly to `(tenant, domain, encoder_digest)`.
    pub fn compile_shadow_candidate(
        &self,
        model: &SemanticCompilerModel,
        domain: &str,
        proposer: &str,
        mechanism_override: Option<ContinualMechanism>,
    ) -> Result<SemanticAdapterBank> {
        let _guard = self.access.lock();
        let domain = domain.trim();
        let enc_digest = encoder_digest_of(model);
        let mech = mechanism_override.unwrap_or(self.config.mechanism);

        let st = self.state.read();
        let rows: Vec<SemanticObservationRecord> = st
            .observations
            .iter()
            .filter(|o| {
                o.domain == domain
                    && o.encoder_digest == enc_digest
                    && o.partition == Partition::Train
                    && !o.quarantined
                    && o.source.is_trainable()
            })
            .cloned()
            .collect();
        drop(st);

        let mut pos_by_lbl: BTreeMap<String, Vec<Vec<f32>>> = BTreeMap::new();
        let mut neg_by_lbl: BTreeMap<String, Vec<Vec<f32>>> = BTreeMap::new();
        let mut ood_negs: Vec<Vec<f32>> = Vec::new();
        let mut train_n = 0usize;
        let mut neg_n = 0usize;

        for r in &rows {
            if let Some(lbl) = &r.label {
                if lbl == BACKGROUND_LABEL {
                    if ood_negs.len() < 128 {
                        ood_negs.push(r.vec.clone());
                    }
                    continue;
                }
                pos_by_lbl
                    .entry(lbl.clone())
                    .or_default()
                    .push(r.vec.clone());
                train_n += 1;
            }
            if let Some(wlbl) = &r.wrong_label {
                neg_by_lbl
                    .entry(wlbl.clone())
                    .or_default()
                    .push(r.vec.clone());
                neg_n += 1;
            }
        }
        if pos_by_lbl.is_empty() {
            bail!("no trainable observations in domain `{domain}` for encoder `{enc_digest}`");
        }

        let mut entries: BTreeMap<String, SemanticLabelMemory> = BTreeMap::new();
        for (lbl, vecs) in pos_by_lbl {
            let dim = vecs[0].len();
            let mut centroid = vec![0.0_f32; dim];
            for v in &vecs {
                for (dst, &x) in centroid.iter_mut().zip(v.iter()) {
                    *dst += x;
                }
            }
            l2_normalize_vec(&mut centroid);

            let mut sub_prototypes: Vec<Vec<f32>> = Vec::new();
            if matches!(
                mech,
                ContinualMechanism::MultiPrototype | ContinualMechanism::MultiPrototypeHardNeg
            ) {
                for v in &vecs {
                    if sub_prototypes.len() >= self.config.max_prototypes_per_label {
                        break;
                    }
                    let max_sim = sub_prototypes
                        .iter()
                        .map(|p| cosine_f32(p.as_slice(), v.as_slice()))
                        .fold(f32::NEG_INFINITY, f32::max);
                    if sub_prototypes.is_empty() || max_sim < self.config.diversity_cos_threshold {
                        sub_prototypes.push(v.clone());
                    }
                }
            } else if mech == ContinualMechanism::CentroidEma {
                sub_prototypes.push(centroid.clone());
            }

            let mut hard_negatives: Vec<Vec<f32>> = Vec::new();
            if mech == ContinualMechanism::MultiPrototypeHardNeg {
                if let Some(nvs) = neg_by_lbl.get(&lbl) {
                    for nv in nvs {
                        if hard_negatives.len() >= self.config.max_neg_prototypes_per_label {
                            break;
                        }
                        let max_sim = hard_negatives
                            .iter()
                            .map(|p| cosine_f32(p.as_slice(), nv.as_slice()))
                            .fold(f32::NEG_INFINITY, f32::max);
                        if hard_negatives.is_empty()
                            || max_sim < self.config.diversity_cos_threshold
                        {
                            hard_negatives.push(nv.clone());
                        }
                    }
                }
            }

            entries.insert(
                lbl.clone(),
                SemanticLabelMemory {
                    label: lbl,
                    support_count: vecs.len(),
                    neg_count: hard_negatives.len(),
                    centroid,
                    sub_prototypes,
                    hard_negatives,
                },
            );
        }

        // Enforce strict label & byte budgets by evicting lowest-support classes first.
        while entries.len() > self.config.max_labels
            || entries
                .values()
                .map(SemanticLabelMemory::estimated_bytes)
                .sum::<usize>()
                > self.config.max_memory_bytes
        {
            let Some(drop_lbl) = entries
                .values()
                .min_by_key(|m| (m.support_count, m.label.clone()))
                .map(|m| m.label.clone())
            else {
                break;
            };
            entries.remove(&drop_lbl);
        }

        let mut st = self.state.write();
        st.sequence += 1;
        let seq = st.sequence;
        let now = now_iso8601();
        let adapter_id = format!("semadp-{domain}-s{seq}");
        let mut bank = SemanticAdapterBank {
            adapter_id: adapter_id.clone(),
            tenant: self.tenant.clone(),
            domain: domain.to_string(),
            capability: "choice".to_string(),
            encoder_digest: enc_digest,
            mechanism: mech,
            generation: st.generation + 1,
            proposer: proposer.to_string(),
            state: ContinualAdapterState::Shadow,
            created_at: now.clone(),
            updated_at: now,
            train_samples: train_n,
            hard_neg_samples: neg_n,
            validation_evidence: None,
            entries,
            ood_negatives: ood_negs,
            bank_sha256: String::new(),
        };
        bank.seal()?;
        st.candidates
            .entry(domain.to_string())
            .or_default()
            .push(bank.clone());
        drop(st);
        self.append_audit(
            "compile_shadow",
            proposer,
            domain,
            &adapter_id,
            &format!(
                "labels={} bytes={}",
                bank.entries.len(),
                bank.estimated_bytes()
            ),
        );
        self.persist()?;
        Ok(bank)
    }

    /// Independently validate a shadow adapter against held-out Validation items
    /// (distinct principal rule enforced: `validator != proposer`).
    pub fn validate_candidate(
        &self,
        model: &SemanticCompilerModel,
        req: SemanticValidationRequest<'_>,
    ) -> Result<SemanticAdapterBank> {
        let SemanticValidationRequest {
            domain,
            adapter_id,
            validator,
            candidate_descs,
            heldout_ood,
            min_accuracy,
            max_ood_far,
        } = req;
        let _guard = self.access.lock();
        let enc_digest = encoder_digest_of(model);
        let mut st = self.state.write();
        let val_rows: Vec<(Vec<f32>, String, Option<String>)> = st
            .observations
            .iter()
            .filter(|o| {
                o.domain == domain
                    && o.encoder_digest == enc_digest
                    && o.partition == Partition::Validation
                    && !o.quarantined
                    && o.source.is_trainable()
                    && o.label.as_deref().is_some_and(|l| l != BACKGROUND_LABEL)
            })
            .filter_map(|o| Some((o.vec.clone(), o.label.clone()?, o.text_preview.clone())))
            .collect();

        let bank = st
            .candidates
            .get_mut(domain)
            .and_then(|v| v.iter_mut().find(|b| b.adapter_id == adapter_id))
            .ok_or_else(|| {
                anyhow::anyhow!("adapter `{adapter_id}` not found in domain `{domain}`")
            })?;
        if bank.proposer == validator {
            bail!(
                "validator `{validator}` must be distinct from proposer `{}`",
                bank.proposer
            );
        }
        if bank.encoder_digest != enc_digest {
            bail!("adapter encoder_digest mismatch against active model");
        }
        bank.verify_integrity()?;

        // Evaluate candidate bank on held-out Validation vectors (or candidate texts when available).
        let mut ok = 0usize;
        let mut cov = 0usize;
        for (vec, gold, preview) in &val_rows {
            if let Some(txt) = preview {
                let out = self.score_with_bank(model, Some(&*bank), txt, candidate_descs);
                if !out.abstained {
                    cov += 1;
                    if out.choice.as_deref() == Some(gold.as_str()) {
                        ok += 1;
                    }
                }
            } else {
                // Vector-only validation (privacy mode where raw text is not persisted)
                let best = bank
                    .entries
                    .values()
                    .max_by(|a, b| {
                        cosine_f32(vec, &a.centroid).total_cmp(&cosine_f32(vec, &b.centroid))
                    })
                    .map(|e| (e.label.as_str(), cosine_f32(vec, &e.centroid)));
                if let Some((lbl, sim)) = best {
                    if f64::from(sim) >= self.config.proto_accept_floor {
                        cov += 1;
                        if lbl == gold {
                            ok += 1;
                        }
                    }
                }
            }
        }
        let mut ood_fa = 0usize;
        for q in heldout_ood {
            let out = self.score_with_bank(model, Some(bank), q, candidate_descs);
            if !out.abstained {
                ood_fa += 1;
            }
        }

        let n_val = val_rows.len().max(1) as f64;
        let acc = ok as f64 / n_val;
        let coverage = cov as f64 / n_val;
        let sel_acc = if cov > 0 { ok as f64 / cov as f64 } else { 0.0 };
        let far = if heldout_ood.is_empty() {
            0.0
        } else {
            ood_fa as f64 / heldout_ood.len() as f64
        };
        let passed = val_rows.is_empty() || (acc >= min_accuracy && far <= max_ood_far);
        let ev_dig = sha256_hex(
            format!(
                "{adapter_id}|{validator}|{acc:.6}|{far:.6}|{}",
                val_rows.len()
            )
            .as_bytes(),
        );
        bank.validation_evidence = Some(AdapterValidationEvidence {
            validator: validator.to_string(),
            evaluated_at: now_iso8601(),
            samples: val_rows.len(),
            accuracy: acc,
            coverage,
            selective_accuracy: sel_acc,
            ood_far: far,
            passed,
            evidence_digest: ev_dig,
        });
        bank.state = if passed {
            ContinualAdapterState::Validated
        } else {
            ContinualAdapterState::RolledBack
        };
        bank.updated_at = now_iso8601();
        bank.seal()?;
        let out_bank = bank.clone();
        drop(st);
        self.append_audit(
            "validate_shadow",
            validator,
            domain,
            adapter_id,
            &format!(
                "passed={passed} acc={acc:.4} far={far:.4} samples={}",
                val_rows.len()
            ),
        );
        self.persist()?;
        Ok(out_bank)
    }

    pub fn promote_candidate(
        &self,
        domain: &str,
        adapter_id: &str,
        actor: &str,
    ) -> Result<SemanticAdapterBank> {
        let _guard = self.access.lock();
        let mut st = self.state.write();
        let pos = st
            .candidates
            .get(domain)
            .and_then(|v| v.iter().position(|b| b.adapter_id == adapter_id))
            .ok_or_else(|| anyhow::anyhow!("adapter `{adapter_id}` not found in `{domain}`"))?;
        let mut bank = st.candidates.get(domain).unwrap()[pos].clone();
        if bank.state != ContinualAdapterState::Validated {
            bail!(
                "adapter `{adapter_id}` must be Validated before promotion (currently `{}`)",
                bank.state.as_str()
            );
        }
        if st.revoked_digests.contains_key(&bank.bank_sha256) {
            bail!(
                "revoked adapter digest `{}` cannot be promoted",
                bank.bank_sha256
            );
        }
        if let Some(ev) = &bank.validation_evidence {
            if !ev.passed {
                bail!("adapter `{adapter_id}` failed validation gate");
            }
        }
        if let Some(prev) = st.active.remove(domain) {
            let mut demoted = prev;
            demoted.state = ContinualAdapterState::RolledBack;
            demoted.updated_at = now_iso8601();
            let _ = demoted.seal();
            st.previous_active.insert(domain.to_string(), demoted);
        }
        st.generation += 1;
        bank.generation = st.generation;
        bank.state = ContinualAdapterState::Active;
        bank.updated_at = now_iso8601();
        bank.seal()?;
        st.candidates.get_mut(domain).unwrap()[pos] = bank.clone();
        st.active.insert(domain.to_string(), bank.clone());
        drop(st);
        self.append_audit(
            "promote",
            actor,
            domain,
            adapter_id,
            &format!("gen={}", bank.generation),
        );
        self.persist()?;
        Ok(bank)
    }

    pub fn rollback_domain(
        &self,
        domain: &str,
        actor: &str,
    ) -> Result<Option<SemanticAdapterBank>> {
        let _guard = self.access.lock();
        let mut st = self.state.write();
        st.active.remove(domain);
        let restored = if let Some(mut prev) = st.previous_active.remove(domain) {
            if st.revoked_digests.contains_key(&prev.bank_sha256) {
                None
            } else {
                st.generation += 1;
                prev.generation = st.generation;
                prev.state = ContinualAdapterState::Active;
                prev.updated_at = now_iso8601();
                prev.seal()?;
                st.active.insert(domain.to_string(), prev.clone());
                Some(prev)
            }
        } else {
            None
        };
        drop(st);
        self.append_audit(
            "rollback",
            actor,
            domain,
            domain,
            if restored.is_some() {
                "restored_previous"
            } else {
                "cleared_to_zero_shot"
            },
        );
        self.persist()?;
        Ok(restored)
    }

    pub fn revoke_domain(&self, domain: &str, actor: &str, reason: &str) -> Result<()> {
        let _guard = self.access.lock();
        let mut st = self.state.write();
        if let Some(mut act) = st.active.remove(domain) {
            st.revoked_digests
                .insert(act.bank_sha256.clone(), reason.to_string());
            act.state = ContinualAdapterState::Revoked;
            act.updated_at = now_iso8601();
            let _ = act.seal();
        }
        let mut extra_revokes: Vec<String> = Vec::new();
        if let Some(cands) = st.candidates.get_mut(domain) {
            for b in cands
                .iter_mut()
                .filter(|b| b.state == ContinualAdapterState::Active)
            {
                extra_revokes.push(b.bank_sha256.clone());
                b.state = ContinualAdapterState::Revoked;
            }
        }
        for dig in extra_revokes {
            st.revoked_digests.insert(dig, reason.to_string());
        }
        st.generation += 1;
        drop(st);
        self.append_audit("revoke", actor, domain, domain, reason);
        self.persist()?;
        Ok(())
    }

    pub fn active_bank_for(
        &self,
        domain: &str,
        encoder_digest: &str,
    ) -> Option<SemanticAdapterBank> {
        let st = self.state.read();
        let bank = st.active.get(domain)?;
        if bank.state != ContinualAdapterState::Active
            || bank.tenant != self.tenant
            || bank.encoder_digest != encoder_digest
            || st.revoked_digests.contains_key(&bank.bank_sha256)
            || bank.verify_integrity().is_err()
        {
            return None;
        }
        Some(bank.clone())
    }

    pub fn status(&self) -> serde_json::Value {
        let st = self.state.read();
        let quarantined_count = st.observations.iter().filter(|o| o.quarantined).count();
        let train_count = st
            .observations
            .iter()
            .filter(|o| !o.quarantined && o.partition == Partition::Train)
            .count();
        let val_count = st
            .observations
            .iter()
            .filter(|o| !o.quarantined && o.partition == Partition::Validation)
            .count();
        let active_summary: BTreeMap<String, serde_json::Value> = st
            .active
            .iter()
            .map(|(dom, b)| {
                (
                    dom.clone(),
                    serde_json::json!({
                        "adapter_id": b.adapter_id,
                        "generation": b.generation,
                        "encoder_digest": &b.encoder_digest[..12.min(b.encoder_digest.len())],
                        "labels": b.entries.len(),
                        "bytes": b.estimated_bytes(),
                        "mechanism": b.mechanism,
                        "bank_sha256": &b.bank_sha256[..12.min(b.bank_sha256.len())],
                    }),
                )
            })
            .collect();
        serde_json::json!({
            "tenant": self.tenant,
            "generation": st.generation,
            "observations_total": st.observations.len(),
            "train_observations": train_count,
            "validation_observations": val_count,
            "quarantined_contradictions": quarantined_count,
            "active_domains": active_summary,
            "revoked_digests_count": st.revoked_digests.len(),
        })
    }

    /// Evaluate Choice over `candidates` using the frozen `SemanticCompilerModel` plus
    /// any verified/active `SemanticAdapterBank`, preserving structural & OOD guards.
    pub fn decide_with_active(
        &self,
        model: &SemanticCompilerModel,
        domain: &str,
        query: &str,
        candidates: &[(String, String)],
    ) -> ContinualDecisionOutcome {
        let enc_digest = encoder_digest_of(model);
        let bank = self.active_bank_for(domain, &enc_digest);
        self.score_with_bank(model, bank.as_ref(), query, candidates)
    }

    pub fn score_with_bank(
        &self,
        model: &SemanticCompilerModel,
        bank: Option<&SemanticAdapterBank>,
        query: &str,
        candidates: &[(String, String)],
    ) -> ContinualDecisionOutcome {
        let base: SemanticChoiceOutcome = if model.spec.v95.is_some() {
            decide_v95_choice(model, query, candidates)
        } else {
            model.decide(query, candidates)
        };
        let Some(bank) = bank else {
            return ContinualDecisionOutcome {
                choice: base.choice,
                abstained: base.abstained,
                reason: base.reason,
                confidence: base.confidence,
                margin: base.margin,
                missing_candidate: base.missing_candidate,
                ambiguous: base.ambiguous,
                adapted: false,
                adapter_id: None,
                adapter_generation: 0,
                base_choice: None,
                base_abstained: base.abstained,
                matched_proto_cos: 0.0,
                hard_neg_penalty_applied: 0.0,
                ranking: base.ranking,
                action_authorized: false,
            };
        };

        // Never bypass prompt-injection / negated-command safety guards.
        let rep = extract_intent_representation(query);
        if rep.polarity == IntentPolarity::ActionNegated || base.reason == "command_negation_guard"
        {
            return ContinualDecisionOutcome {
                choice: None,
                abstained: true,
                reason: "command_negation_guard".to_string(),
                confidence: 0.99,
                margin: base.margin,
                missing_candidate: false,
                ambiguous: false,
                adapted: false,
                adapter_id: Some(bank.adapter_id.clone()),
                adapter_generation: bank.generation,
                base_choice: base.choice,
                base_abstained: base.abstained,
                matched_proto_cos: 0.0,
                hard_neg_penalty_applied: 0.0,
                ranking: base.ranking,
                action_authorized: false,
            };
        }

        let q_vec = encode_query_vec_cpu(model, query);
        let ood_neg_max = bank
            .ood_negatives
            .iter()
            .map(|v| f64::from(cosine_f32(&q_vec, v)))
            .fold(f64::NEG_INFINITY, f64::max);

        // Compute base logit & metadata lookup for candidate labels.
        let mut scored: Vec<(String, f64, f64, f64, f64)> = Vec::with_capacity(candidates.len());
        let mut base_score_map: BTreeMap<String, f64> = BTreeMap::new();
        let mut base_meta_map: BTreeMap<String, &SemanticScoredCandidate> = BTreeMap::new();
        for (idx, r) in base.ranking.iter().enumerate() {
            // Preserve base preference ordering monotonically when prototypes don't cover a class.
            let base_val = r.compatibility_prob.clamp(0.0, 1.0)
                + 0.15 * r.raw_logit.clamp(-2.0, 2.0)
                + (candidates.len().saturating_sub(idx)) as f64 * 1e-4;
            base_score_map.insert(r.label.clone(), base_val);
            base_meta_map.insert(r.label.clone(), r);
        }

        let mut any_adapted = false;
        for (lbl, desc) in candidates {
            let base_s = base_score_map.get(lbl).copied().unwrap_or(0.0);
            let desc_v = encode_query_vec_cpu(model, desc);
            let d_sim = f64::from(cosine_f32(&q_vec, &desc_v));
            let prior_s = base_s + 0.35 * d_sim;
            if let Some(mem) = bank.entries.get(lbl) {
                any_adapted = true;
                let n = mem.support_count as f64;
                let rel_w = (n / (n + self.config.reliability_prior_k)).clamp(0.15, 0.95);
                let cent_sim = f64::from(cosine_f32(&q_vec, &mem.centroid));
                let sub_sim = mem
                    .sub_prototypes
                    .iter()
                    .map(|p| f64::from(cosine_f32(&q_vec, p)))
                    .fold(cent_sim, f64::max);
                let proto_sim = 0.50 * cent_sim + 0.50 * sub_sim;
                let neg_sim = mem
                    .hard_negatives
                    .iter()
                    .map(|nv| f64::from(cosine_f32(&q_vec, nv)))
                    .fold(0.0_f64, f64::max)
                    .max(0.0);
                let neg_pen = if neg_sim > 0.58 {
                    self.config.hard_neg_penalty * (neg_sim - 0.58)
                } else {
                    0.0
                };
                // Gate continual boost against partial domain coverage so unobserved classes keep zero-shot prior rank.
                let cov_ratio =
                    (bank.entries.len() as f64 / candidates.len().max(1) as f64).clamp(0.0, 1.0);
                let cov_gap = (1.0 - cov_ratio).max(0.0);
                let boost_floor = if cov_gap > 0.05 {
                    self.config.proto_accept_floor + 0.16 * cov_gap
                } else {
                    0.15
                };
                let act_sim = (proto_sim - boost_floor).max(0.0);
                let delta = self.config.proto_logit_weight * rel_w * act_sim - neg_pen;
                scored.push((lbl.clone(), prior_s + delta, proto_sim, cent_sim, neg_pen));
            } else {
                // Zero-shot description fallback stays on exact shared `prior_s` scale without collapse.
                scored.push((lbl.clone(), prior_s, d_sim, d_sim, 0.0));
            }
        }
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let Some((top_lbl, top_score, top_proto_cos, top_cent_cos, top_neg_pen)) =
            scored.first().cloned()
        else {
            return ContinualDecisionOutcome {
                choice: None,
                abstained: true,
                reason: "empty_candidates".to_string(),
                confidence: 0.0,
                margin: 0.0,
                missing_candidate: true,
                ambiguous: false,
                adapted: false,
                adapter_id: Some(bank.adapter_id.clone()),
                adapter_generation: bank.generation,
                base_choice: base.choice,
                base_abstained: base.abstained,
                matched_proto_cos: 0.0,
                hard_neg_penalty_applied: 0.0,
                ranking: Vec::new(),
                action_authorized: false,
            };
        };

        let second_score = scored.get(1).map(|x| x.1).unwrap_or(top_score - 1.0);
        let raw_margin = (top_score - second_score).max(0.0);
        let max_s = top_score;
        let exps: Vec<f64> = scored
            .iter()
            .map(|s| ((s.1 - max_s) / 0.25).exp())
            .collect();
        let sum_e: f64 = exps.iter().sum::<f64>().max(1e-9);
        let top_prob = exps[0] / sum_e;
        let second_prob = exps.get(1).copied().unwrap_or(0.0) / sum_e;
        let prob_margin = (top_prob - second_prob).max(0.0);

        let ranking: Vec<SemanticScoredCandidate> = scored
            .iter()
            .zip(exps.iter())
            .map(|((lbl, sc, p_sim, _c_sim, n_pen), e)| {
                let meta = base_meta_map.get(lbl).copied();
                SemanticScoredCandidate {
                    label: lbl.clone(),
                    description_sha256: meta
                        .map(|m| m.description_sha256.clone())
                        .unwrap_or_else(|| sha256_hex(lbl.as_bytes())),
                    raw_logit: *sc,
                    compatibility_prob: e / sum_e,
                    dense_cosine: *p_sim,
                    maxsim_coverage: meta.map_or(0.0, |m| m.maxsim_coverage),
                    lexical_support: meta.map_or(0.0, |m| m.lexical_support),
                    role_penalty: *n_pen,
                    features: meta.map_or([0.0; NUM_PAIRWISE_FEATURES], |m| m.features),
                }
            })
            .collect();

        // Reliability & OOD safety check:
        // Accept adapted prediction only if BOTH centroid and sub-prototype similarity clear explicit
        // floors, top margin is distinct, and query is closer to class memory than explicit OOD negatives.
        let ood_blocked = !bank.ood_negatives.is_empty() && ood_neg_max >= top_proto_cos - 0.04;
        let proto_covers_top = bank.entries.contains_key(&top_lbl);
        let cov_ratio =
            (bank.entries.len() as f64 / candidates.len().max(1) as f64).clamp(0.0, 1.0);
        let cov_gap = (1.0 - cov_ratio).max(0.0);
        let base_floor = if proto_covers_top && bank.entries[&top_lbl].support_count >= 3 {
            self.config.proto_accept_floor
        } else {
            self.config.proto_accept_floor + 0.04
        };
        let eff_floor = base_floor + 0.16 * cov_gap;
        let accepted = if !any_adapted {
            !base.abstained
        } else if proto_covers_top {
            !ood_blocked
                && top_proto_cos >= eff_floor
                && top_cent_cos >= eff_floor * 0.84
                && raw_margin >= self.config.min_margin_floor
                && top_neg_pen < 0.35
        } else {
            !base.abstained && !ood_blocked && raw_margin >= self.config.min_margin_floor
        };

        let confidence = if accepted {
            let proto_excess = ((top_proto_cos - eff_floor) / 0.22).clamp(0.0, 1.0);
            let margin_strength = (raw_margin / 0.45).clamp(0.0, 1.0);
            let proto_conf = (0.48 + 0.34 * proto_excess + 0.17 * margin_strength).clamp(0.0, 0.99);
            (0.40 * top_prob + 0.60 * proto_conf).clamp(0.0, 0.99)
        } else {
            (1.0 - top_proto_cos.clamp(0.0, 0.95)).clamp(0.4, 0.99)
        };

        let reason = if accepted {
            if base.abstained || base.choice.as_deref() != Some(top_lbl.as_str()) {
                "continual_semantic_adapted".to_string()
            } else {
                base.reason
            }
        } else if ood_blocked {
            "continual_ood_negative_blocked".to_string()
        } else {
            "continual_semantic_abstained".to_string()
        };

        ContinualDecisionOutcome {
            choice: accepted.then_some(top_lbl),
            abstained: !accepted,
            reason,
            confidence,
            margin: prob_margin,
            missing_candidate: !accepted,
            ambiguous: !accepted && raw_margin < self.config.min_margin_floor,
            adapted: any_adapted && proto_covers_top,
            adapter_id: Some(bank.adapter_id.clone()),
            adapter_generation: bank.generation,
            base_choice: base.choice,
            base_abstained: base.abstained,
            matched_proto_cos: top_proto_cos,
            hard_neg_penalty_applied: top_neg_pen,
            ranking,
            action_authorized: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic_compiler::{train_semantic_model, ContrastiveGroup, SemanticTrainConfig};

    fn test_temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "alr_continual_sem_{tag}_{}_{}",
            std::process::id(),
            &sha256_hex(now_iso8601().as_bytes())[..8]
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test temp dir");
        dir
    }

    fn mini_model(seed: u64) -> SemanticCompilerModel {
        let groups = vec![
            ContrastiveGroup {
                query: "two duplicate charges appeared on my debit statement".into(),
                candidate_descriptions: vec![
                    "Customer reports duplicate charge on card statement".into(),
                    "Customer asks to reset online portal password".into(),
                ],
                positive_index: Some(0),
                teacher_probs: None,
            },
            ContrastiveGroup {
                query: "cannot log in portal says password invalid".into(),
                candidate_descriptions: vec![
                    "Customer reports duplicate charge on card statement".into(),
                    "Customer asks to reset online portal password".into(),
                ],
                positive_index: Some(1),
                teacher_probs: None,
            },
            ContrastiveGroup {
                query: "transfer funds to another account immediately".into(),
                candidate_descriptions: vec![
                    "Customer wants to send an outgoing bank transfer".into(),
                    "Customer asks to inspect account statements".into(),
                ],
                positive_index: Some(0),
                teacher_probs: None,
            },
        ];
        train_semantic_model(
            &groups,
            None,
            &[],
            &SemanticTrainConfig {
                dim: 32,
                epochs: 6,
                subword_buckets: 256,
                seed,
                ..SemanticTrainConfig::default()
            },
        )
        .expect("train test semantic model")
    }

    #[test]
    fn continual_semantic_governed_lifecycle_persistence_and_rollback() {
        let root = test_temp_dir("lifecycle");
        let model = mini_model(7);
        let cfg = SemanticAdapterConfig {
            proto_accept_floor: 0.52,
            min_margin_floor: 0.005,
            ..SemanticAdapterConfig::default()
        };
        let store = ContinualSemanticStore::open(&root, "tenant-a", cfg.clone()).expect("open");

        let cands = vec![
            (
                "freeze_card".to_string(),
                "Freeze lost physical credit card".to_string(),
            ),
            (
                "wire_hold".to_string(),
                "Incoming international wire transfer on hold".to_string(),
            ),
        ];

        // Train items + Validation items for two distinct classes
        for txt in [
            "lock my plastic card someone stole my wallet",
            "block lost credit card right away",
            "freeze stolen mastercard immediately",
        ] {
            store
                .ingest_observation(
                    &model,
                    SemanticObservationInput {
                        domain: "banking",
                        text: txt,
                        label: Some("freeze_card"),
                        wrong_label: None,
                        source: SupervisionSource::RealTeacher,
                        actor: "teacher-1",
                        explicit_partition: Some(Partition::Train),
                        persist_preview: true,
                    },
                )
                .expect("ingest freeze train");
        }
        for txt in [
            "overseas remittance payment stuck pending clearance",
            "international wire stuck awaiting compliance release",
            "cross border bank transfer held in verification",
        ] {
            store
                .ingest_observation(
                    &model,
                    SemanticObservationInput {
                        domain: "banking",
                        text: txt,
                        label: Some("wire_hold"),
                        wrong_label: None,
                        source: SupervisionSource::RealTeacher,
                        actor: "teacher-1",
                        explicit_partition: Some(Partition::Train),
                        persist_preview: true,
                    },
                )
                .expect("ingest wire train");
        }
        store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "banking",
                    text: "lock stolen plastic card today",
                    label: Some("freeze_card"),
                    wrong_label: None,
                    source: SupervisionSource::HumanVerified,
                    actor: "reviewer-1",
                    explicit_partition: Some(Partition::Validation),
                    persist_preview: true,
                },
            )
            .expect("ingest val 1");
        store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "banking",
                    text: "overseas bank remittance stuck in hold",
                    label: Some("wire_hold"),
                    wrong_label: None,
                    source: SupervisionSource::HumanVerified,
                    actor: "reviewer-1",
                    explicit_partition: Some(Partition::Validation),
                    persist_preview: true,
                },
            )
            .expect("ingest val 2");

        let shadow = store
            .compile_shadow_candidate(&model, "banking", "proposer-alice", None)
            .expect("compile shadow");
        assert_eq!(shadow.state, ContinualAdapterState::Shadow);
        // Active is still empty while only Shadow exists
        assert!(store
            .active_bank_for("banking", &encoder_digest_of(&model))
            .is_none());
        // Cannot skip Validation -> Active directly
        assert!(store
            .promote_candidate("banking", &shadow.adapter_id, "promoter-carol")
            .is_err());
        // Same principal cannot self-validate
        assert!(store
            .validate_candidate(
                &model,
                SemanticValidationRequest {
                    domain: "banking",
                    adapter_id: &shadow.adapter_id,
                    validator: "proposer-alice",
                    candidate_descs: &cands,
                    heldout_ood: &[],
                    min_accuracy: 0.5,
                    max_ood_far: 0.2,
                },
            )
            .is_err());

        let validated = store
            .validate_candidate(
                &model,
                SemanticValidationRequest {
                    domain: "banking",
                    adapter_id: &shadow.adapter_id,
                    validator: "validator-bob",
                    candidate_descs: &cands,
                    heldout_ood: &[
                        "weather forecast sunshine thunderstorm clouds tomorrow".to_string()
                    ],
                    min_accuracy: 0.5,
                    max_ood_far: 0.0,
                },
            )
            .expect("validate shadow");
        assert_eq!(
            validated.state,
            ContinualAdapterState::Validated,
            "unexpected validation evidence: {:?}",
            validated.validation_evidence
        );

        let active = store
            .promote_candidate("banking", &shadow.adapter_id, "promoter-carol")
            .expect("promote validated");
        assert_eq!(active.state, ContinualAdapterState::Active);

        let out_before = store.decide_with_active(
            &model,
            "banking",
            "lock stolen credit card right away",
            &cands,
        );
        assert_eq!(out_before.choice.as_deref(), Some("freeze_card"));
        assert!(out_before.adapted);
        assert!(!out_before.action_authorized);

        // Simulated restart from disk
        drop(store);
        let reopened = ContinualSemanticStore::open(&root, "tenant-a", cfg).expect("reopen");
        let reloaded_bank = reopened
            .active_bank_for("banking", &encoder_digest_of(&model))
            .expect("active reloaded after restart");
        assert_eq!(reloaded_bank.adapter_id, active.adapter_id);
        let out_after = reopened.decide_with_active(
            &model,
            "banking",
            "lock stolen credit card right away",
            &cands,
        );
        assert_eq!(out_after.choice, out_before.choice);
        assert_eq!(out_after.adapter_id, out_before.adapter_id);

        // Atomic rollback clears active back to zero-shot when no prior active exists
        let restored = reopened
            .rollback_domain("banking", "promoter-carol")
            .expect("rollback");
        assert!(restored.is_none());
        assert!(reopened
            .active_bank_for("banking", &encoder_digest_of(&model))
            .is_none());

        // Promote a new candidate, then revoke and verify re-promotion fails
        let shadow2 = reopened
            .compile_shadow_candidate(&model, "banking", "proposer-alice", None)
            .expect("compile 2");
        reopened
            .validate_candidate(
                &model,
                SemanticValidationRequest {
                    domain: "banking",
                    adapter_id: &shadow2.adapter_id,
                    validator: "validator-bob",
                    candidate_descs: &cands,
                    heldout_ood: &[],
                    min_accuracy: 0.5,
                    max_ood_far: 0.5,
                },
            )
            .expect("validate 2");
        let act2 = reopened
            .promote_candidate("banking", &shadow2.adapter_id, "promoter-carol")
            .expect("promote 2");
        reopened
            .revoke_domain("banking", "sec-admin", "stale policy")
            .expect("revoke");
        assert!(reopened
            .active_bank_for("banking", &encoder_digest_of(&model))
            .is_none());
        assert!(reopened
            .promote_candidate("banking", &act2.adapter_id, "promoter-carol")
            .is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn continual_semantic_conflict_quarantine_correction_and_hard_negatives() {
        let root = test_temp_dir("quarantine");
        let model = mini_model(13);
        let store =
            ContinualSemanticStore::open(&root, "tenant-b", SemanticAdapterConfig::default())
                .expect("open");

        let (id1, _, q1) = store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "support",
                    text: "my package box arrived crushed and broken",
                    label: Some("damaged_parcel"),
                    wrong_label: None,
                    source: SupervisionSource::RealTeacher,
                    actor: "teacher-1",
                    explicit_partition: Some(Partition::Train),
                    persist_preview: true,
                },
            )
            .expect("ingest 1");
        assert!(!q1);

        // Conflicting label at same authority rank quarantines cleanly rather than overwriting
        let (id2, _, q2) = store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "support",
                    text: "my package box arrived crushed and broken",
                    label: Some("billing_refund"),
                    wrong_label: None,
                    source: SupervisionSource::RealTeacher,
                    actor: "teacher-2",
                    explicit_partition: Some(Partition::Train),
                    persist_preview: true,
                },
            )
            .expect("ingest conflict");
        assert_eq!(id1, id2);
        assert!(q2);

        // Compiling must exclude quarantined rows -> fails when only quarantined observation exists
        assert!(store
            .compile_shadow_candidate(&model, "support", "proposer-a", None)
            .is_err());

        // Explicit higher-authority human correction with `wrong_label` resolves quarantine and stores hard negative
        let (_, _, q3) = store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "support",
                    text: "my package box arrived crushed and broken",
                    label: Some("packaging_claim"),
                    wrong_label: Some("damaged_parcel"),
                    source: SupervisionSource::HumanVerified,
                    actor: "human-supervisor",
                    explicit_partition: Some(Partition::Train),
                    persist_preview: true,
                },
            )
            .expect("explicit correction");
        assert!(!q3);

        // Also seed a genuine `damaged_parcel` positive so the demoted wrong_label populates hard_negatives
        store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "support",
                    text: "shipment water damage ruined electronics inside",
                    label: Some("damaged_parcel"),
                    wrong_label: None,
                    source: SupervisionSource::HumanVerified,
                    actor: "human-supervisor",
                    explicit_partition: Some(Partition::Train),
                    persist_preview: true,
                },
            )
            .expect("ingest genuine damaged_parcel");

        let bank = store
            .compile_shadow_candidate(&model, "support", "proposer-a", None)
            .expect("compile after correction");
        assert!(bank.entries.contains_key("packaging_claim"));
        assert_eq!(bank.entries["damaged_parcel"].hard_negatives.len(), 1);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn continual_semantic_isolation_budget_and_command_negation_guard() {
        let root = test_temp_dir("isolation_budget");
        let model_a = mini_model(19);
        let model_b = mini_model(99);
        let cfg = SemanticAdapterConfig {
            max_labels: 2,
            proto_accept_floor: 0.25,
            min_margin_floor: 0.001,
            ..SemanticAdapterConfig::default()
        };
        let store = ContinualSemanticStore::open(&root, "tenant-c", cfg).expect("open");

        for (lbl, txt, rep) in [
            ("alpha", "alpha issue invoice receipt", 3usize),
            ("beta", "beta issue shipping delay", 1usize),
            ("gamma", "gamma issue coupon code", 2usize),
        ] {
            for i in 0..rep {
                let sample = format!("{txt} sample {i}");
                store
                    .ingest_observation(
                        &model_a,
                        SemanticObservationInput {
                            domain: "commerce",
                            text: &sample,
                            label: Some(lbl),
                            wrong_label: None,
                            source: SupervisionSource::HumanVerified,
                            actor: "auditor",
                            explicit_partition: Some(Partition::Train),
                            persist_preview: true,
                        },
                    )
                    .expect("ingest budget class");
            }
        }

        let bank = store
            .compile_shadow_candidate(&model_a, "commerce", "proposer-1", None)
            .expect("compile budgeted bank");
        // Budget cap max_labels=2 kept alpha(3) & gamma(2) and evicted beta(1)
        assert_eq!(bank.entries.len(), 2);
        assert!(bank.entries.contains_key("alpha"));
        assert!(bank.entries.contains_key("gamma"));
        assert!(!bank.entries.contains_key("beta"));

        let cands = vec![
            (
                "alpha".to_string(),
                "Alpha billing invoice receipt".to_string(),
            ),
            (
                "gamma".to_string(),
                "Gamma discount coupon code".to_string(),
            ),
        ];
        store
            .validate_candidate(
                &model_a,
                SemanticValidationRequest {
                    domain: "commerce",
                    adapter_id: &bank.adapter_id,
                    validator: "validator-2",
                    candidate_descs: &cands,
                    heldout_ood: &[],
                    min_accuracy: 0.0,
                    max_ood_far: 1.0,
                },
            )
            .expect("validate");
        store
            .promote_candidate("commerce", &bank.adapter_id, "promoter-3")
            .expect("promote");

        // Domain & encoder_digest isolation
        assert!(store
            .active_bank_for("other_domain", &encoder_digest_of(&model_a))
            .is_none());
        assert!(store
            .active_bank_for("commerce", &encoder_digest_of(&model_b))
            .is_none());
        assert!(store
            .active_bank_for("commerce", &encoder_digest_of(&model_a))
            .is_some());

        // Negated command protection never bypassed even with active continual adapter
        let guarded = store.decide_with_active(
            &model_a,
            "commerce",
            "please do not cancel my subscription",
            &[
                (
                    "cancel_plan".into(),
                    "Permanently cancel user subscription".into(),
                ),
                (
                    "keep_plan".into(),
                    "Preserve active user subscription".into(),
                ),
            ],
        );
        assert!(guarded.abstained);
        assert_eq!(guarded.reason, "command_negation_guard");
        assert!(!guarded.action_authorized);

        let _ = std::fs::remove_dir_all(&root);
    }
}
