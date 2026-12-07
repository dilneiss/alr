//! Compact, pure-Rust semantic representation & compiler (`ALRSR1`).
//!
//! Compiles learned dense subword/token embeddings, asymmetric query/candidate
//! projections, bidirectional polarity-aware `MaxSim` late interaction, and
//! structural action/target/negation compatibility weights into a bounded,
//! INT8-quantized section embeddable inside `ALRKA1`.
//!
//! Runtime execution uses zero ONNX dependencies, allocates minimal scratch buffers,
//! preserves candidate-order and identifier invariance by construction, and never
//! sets `action_authorized = true`.

use crate::concept_lexicon;
use crate::intent_representation::{extract_intent_representation, fold_text, IntentPolarity};
use crate::knowledge_artifact::sha256_bytes;
use crate::learner::mask_entities_selective;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

pub const SEMANTIC_REPR_MAGIC: &[u8; 8] = b"ALRSR1\0\0";
pub const SEMANTIC_REPR_VERSION: u16 = 1;
/// Specialist-bearing artifacts require a reader that understands their
/// routing. Older readers must reject them, not silently omit the specialist.
pub const SEMANTIC_REPR_SPECIALIST_VERSION: u16 = 2;
const SEMANTIC_SECTION_SPECIALIST_FLAG: u32 = 1 << 31;
pub const SEMANTIC_REPR_CHOICE_PROJECTION_VERSION: u16 = 3;
const SEMANTIC_SECTION_CHOICE_PROJECTION_FLAG: u32 = 1 << 30;
pub const SEMANTIC_REPR_CHOICE_APPLICABILITY_VERSION: u16 = 4;
const SEMANTIC_SECTION_CHOICE_APPLICABILITY_FLAG: u32 = 1 << 29;
pub const REPR_VERSION_V9_0: u32 = 0;
pub const REPR_VERSION_V9_1: u32 = 2;
pub const REPR_VERSION_V9_2: u32 = 3;
pub const REPR_VERSION_V9_3: u32 = 4;
pub const REPR_VERSION_V9_4: u32 = 5;
pub const REPR_VERSION_V9_5: u32 = 6;
pub const REPR_VERSION_V9_6: u32 = 7;
pub const MAX_SEMANTIC_BYTES: usize = 96 * 1024 * 1024;
pub const MAX_SEMANTIC_DIM: usize = 384;
pub const MAX_SEMANTIC_VOCAB: usize = 65_536;
pub const MAX_SUBWORD_BUCKETS: usize = 65_536;
pub const MAX_TOKENS_PER_TEXT: usize = 48;
pub const NUM_PAIRWISE_FEATURES: usize = 24;
pub const NUM_EXTRA_PAIRWISE_FEATURES: usize = 12;
pub const NUM_MISSING_CANDIDATE_FEATURES: usize = 14;
pub const NUM_APPLICABILITY_FEATURES: usize = 16;
pub const NUM_CORRECTNESS_FEATURES: usize = 16;
pub const NUM_RERANKER_FEATURES: usize = 14;
pub const NUM_ROUTER_FEATURES: usize = 10;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RepresentationFlavor {
    SparseRoleR1,
    ContrastiveBiMaxSimR2,
    DistilledSemanticR3,
    #[default]
    CalibratedHybridR4,
    DistilledContextualV91,
}

impl RepresentationFlavor {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SparseRoleR1 => "sparse_role_r1",
            Self::ContrastiveBiMaxSimR2 => "contrastive_bimaxsim_r2",
            Self::DistilledSemanticR3 => "distilled_semantic_r3",
            Self::CalibratedHybridR4 => "calibrated_hybrid_r4",
            Self::DistilledContextualV91 => "distilled_contextual_v91",
        }
    }
}

/// Adaptive lexical-semantic rank fusion and high-precision lexical rescue policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdaptiveFusionSpec {
    pub lex_rank_weight: f64,
    pub concept_rank_weight: f64,
    pub agreement_bonus: f64,
    pub strong_r0_rescue_align: f64,
    pub strong_r0_rescue_margin: f64,
    pub strong_r0_max_conflict: f64,
}

impl Default for AdaptiveFusionSpec {
    fn default() -> Self {
        Self {
            lex_rank_weight: 0.90,
            concept_rank_weight: 0.35,
            agreement_bonus: 0.25,
            strong_r0_rescue_align: 0.38,
            strong_r0_rescue_margin: 0.05,
            strong_r0_max_conflict: 0.20,
        }
    }
}

/// Candidate-set applicability classifier predicting whether any supplied candidate matches cleanly.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MissingCandidateSpec {
    pub weights: Vec<f64>,
    pub bias: f64,
    pub accept_prob: f64,
    pub min_sem_margin: f64,
}

/// Independent factorized V9.2 decision heads separating applicability (`P(valid_exists)`)
/// from selected-candidate correctness (`P(selected == gold | valid)`), calibrated on
/// out-of-fold / held-out splits with optional compact reranker and router integration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactorizedDecisionHeadsSpec {
    pub ablation_mode: String,
    pub app_weights: Vec<f64>,
    pub app_bias: f64,
    #[serde(default)]
    pub app_cons_weights: Vec<f64>,
    #[serde(default)]
    pub app_cons_bias: f64,
    pub app_platt_a: f64,
    pub app_platt_b: f64,
    pub app_threshold: f64,
    pub corr_weights: Vec<f64>,
    pub corr_bias: f64,
    pub corr_platt_a: f64,
    pub corr_platt_b: f64,
    pub corr_threshold: f64,
    pub joint_threshold: f64,
    pub use_joint_product: bool,
    pub min_sem_margin: f64,
    pub oof_trained: bool,
    pub cal_app_ece: f64,
    pub cal_app_brier: f64,
    pub cal_corr_ece: f64,
    pub cal_corr_brier: f64,
    pub cal_joint_ece: f64,
    pub cal_joint_brier: f64,
    pub cal_joint_nll: f64,
}

impl Default for FactorizedDecisionHeadsSpec {
    fn default() -> Self {
        Self {
            ablation_mode: "h3_factorized".to_string(),
            app_weights: vec![0.0; NUM_APPLICABILITY_FEATURES],
            app_bias: 0.0,
            app_cons_weights: Vec::new(),
            app_cons_bias: 0.0,
            app_platt_a: 1.0,
            app_platt_b: 0.0,
            app_threshold: 0.50,
            corr_weights: vec![0.0; NUM_CORRECTNESS_FEATURES],
            corr_bias: 0.0,
            corr_platt_a: 1.0,
            corr_platt_b: 0.0,
            corr_threshold: 0.50,
            joint_threshold: 0.45,
            use_joint_product: true,
            min_sem_margin: 0.02,
            oof_trained: false,
            cal_app_ece: 0.0,
            cal_app_brier: 0.0,
            cal_corr_ece: 0.0,
            cal_corr_brier: 0.0,
            cal_joint_ece: 0.0,
            cal_joint_brier: 0.0,
            cal_joint_nll: 0.0,
        }
    }
}

/// Compact Top-K cross-interaction reranker operating over shortlisted candidates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompactRerankerSpec {
    pub top_k: usize,
    pub blend_weight: f64,
    pub weights: Vec<f64>,
    pub bias: f64,
    pub enabled: bool,
}

impl Default for CompactRerankerSpec {
    fn default() -> Self {
        Self {
            top_k: 5,
            blend_weight: 0.65,
            weights: vec![0.0; NUM_RERANKER_FEATURES],
            bias: 0.0,
            enabled: false,
        }
    }
}

/// Learned request-conditioned router deciding whether exact lexical alignment
/// dominates or complements semantic scoring without dataset IDs or language rules.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LexicalSemanticRouterSpec {
    pub weights: Vec<f64>,
    pub bias: f64,
    pub lex_dominance_threshold: f64,
    pub lex_fusion_weight: f64,
    pub sem_fusion_weight: f64,
    pub agree_bonus: f64,
    pub override_min_r0_align: f64,
    pub override_min_r0_margin: f64,
    pub override_max_conflict: f64,
    pub enabled: bool,
}

impl Default for LexicalSemanticRouterSpec {
    fn default() -> Self {
        Self {
            weights: vec![0.0; NUM_ROUTER_FEATURES],
            bias: 0.0,
            lex_dominance_threshold: 0.55,
            lex_fusion_weight: 0.90,
            sem_fusion_weight: 0.65,
            agree_bonus: 0.30,
            override_min_r0_align: 0.34,
            override_min_r0_margin: 0.04,
            override_max_conflict: 0.25,
            enabled: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticCalibration {
    pub accept_prob: f64,
    pub min_margin: f64,
    pub min_raw_support: f64,
    pub platt_a: f64,
    pub platt_b: f64,
    #[serde(default = "default_w_margin")]
    pub w_margin: f64,
    #[serde(default = "default_w_zscore")]
    pub w_zscore: f64,
    #[serde(default = "default_w_support")]
    pub w_support: f64,
    pub cal_ece: f64,
    pub cal_brier: f64,
    pub target_oos_far: f64,
    pub calibration_digest: String,
}

fn default_w_margin() -> f64 {
    0.28
}
fn default_w_zscore() -> f64 {
    0.12
}
fn default_w_support() -> f64 {
    0.45
}

impl Default for SemanticCalibration {
    fn default() -> Self {
        Self {
            accept_prob: 0.48,
            min_margin: 0.025,
            min_raw_support: 0.14,
            platt_a: 1.0,
            platt_b: 0.0,
            w_margin: default_w_margin(),
            w_zscore: default_w_zscore(),
            w_support: default_w_support(),
            cal_ece: 0.0,
            cal_brier: 0.0,
            target_oos_far: 0.05,
            calibration_digest: "uncalibrated".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SemanticProvenance {
    pub trained_on: String,
    pub teacher_id: String,
    pub seed: u64,
    pub epochs: usize,
    pub train_pairs: usize,
    pub vocab_size: usize,
    pub subword_buckets: usize,
    pub dim: usize,
    pub train_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticModelSpec {
    pub flavor: RepresentationFlavor,
    pub dim: usize,
    pub vocab: Vec<String>,
    pub vocab_idf: Vec<f32>,
    pub vocab_scales: Vec<f32>,
    pub subword_buckets: usize,
    pub subword_scales: Vec<f32>,
    pub mean_center: Vec<f32>,
    pub proj_q: Vec<f32>,
    pub proj_q_bias: Vec<f32>,
    pub proj_c: Vec<f32>,
    pub proj_c_bias: Vec<f32>,
    pub hadamard_weights: Vec<f32>,
    pub head_weights: Vec<f32>,
    pub head_bias: f32,
    pub logit_temp: f32,
    pub calibration: SemanticCalibration,
    pub provenance: SemanticProvenance,
    #[serde(default)]
    pub repr_version: u32,
    #[serde(default)]
    pub ctx_proj_left: Vec<f32>,
    #[serde(default)]
    pub ctx_proj_right: Vec<f32>,
    #[serde(default)]
    pub ctx_neg_proj: Vec<f32>,
    #[serde(default)]
    pub extra_head_weights: Vec<f32>,
    #[serde(default)]
    pub fusion: Option<AdaptiveFusionSpec>,
    #[serde(default)]
    pub missing_head: Option<MissingCandidateSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ctx_gate_weights: Vec<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub factorized_heads: Option<FactorizedDecisionHeadsSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reranker: Option<CompactRerankerSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub router: Option<LexicalSemanticRouterSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v93: Option<crate::semantic_v93::SemanticV93Spec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v94: Option<crate::semantic_v94::SemanticV94ScoreSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v95: Option<crate::semantic_v95::SemanticV95Spec>,
}

/// Compact quantized candidate-conditioned semantic representation.
#[derive(Debug, Clone)]
pub struct SemanticCompilerModel {
    data: SemanticCompilerData,
    content_identity: OnceLock<[u8; 32]>,
}

/// Mutable model data is reached only through the owner's DerefMut, which
/// invalidates derived runtime state and the cached complete identity.
#[derive(Debug, Clone)]
pub struct SemanticCompilerData {
    pub spec: SemanticModelSpec,
    pub(crate) vocab_q: Vec<i8>,
    pub(crate) subword_q: Vec<i8>,
    pub(crate) vocab_lookup: HashMap<String, usize>,
}

impl std::ops::Deref for SemanticCompilerModel {
    type Target = SemanticCompilerData;
    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

impl std::ops::DerefMut for SemanticCompilerModel {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.content_identity.take();
        if let Some(v) = &self.data.spec.v95 {
            v.invalidate_runtime();
        }
        &mut self.data
    }
}

impl SemanticCompilerModel {
    pub(crate) fn from_parts(
        spec: SemanticModelSpec,
        vocab_q: Vec<i8>,
        subword_q: Vec<i8>,
        vocab_lookup: HashMap<String, usize>,
    ) -> Self {
        Self {
            data: SemanticCompilerData {
                spec,
                vocab_q,
                subword_q,
                vocab_lookup,
            },
            content_identity: OnceLock::new(),
        }
    }

    /// Complete serialized model identity, excluding transient runtime caches.
    /// Includes actual lookup state as well as all serialized parameters.
    pub fn content_identity(&self) -> [u8; 32] {
        *self.content_identity.get_or_init(|| {
            let mut h = Sha256::new();
            h.update(b"ALR-complete-semantic-model-v1\0");
            // Streaming avoids allocating a second complete serialized model.
            serde_json::to_writer(&mut h, &self.spec).expect("semantic model spec serialization");
            for q in [&self.vocab_q, &self.subword_q] {
                h.update((q.len() as u64).to_le_bytes());
                for chunk in q.chunks(4096) {
                    let mut bytes = [0u8; 4096];
                    for (dst, src) in bytes.iter_mut().zip(chunk) {
                        *dst = *src as u8;
                    }
                    h.update(&bytes[..chunk.len()]);
                }
            }
            let lookup: BTreeMap<_, _> = self.vocab_lookup.iter().collect();
            h.update((lookup.len() as u64).to_le_bytes());
            for (key, value) in lookup {
                h.update((key.len() as u64).to_le_bytes());
                h.update(key.as_bytes());
                h.update((*value as u64).to_le_bytes());
            }
            h.finalize().into()
        })
    }
}

/// Scored candidate result returned by `SemanticCompilerModel::rank_candidates`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticScoredCandidate {
    pub label: String,
    pub description_sha256: String,
    pub raw_logit: f64,
    pub compatibility_prob: f64,
    pub dense_cosine: f64,
    pub maxsim_coverage: f64,
    pub lexical_support: f64,
    pub role_penalty: f64,
    pub features: [f64; NUM_PAIRWISE_FEATURES],
}

/// Explicit decomposition of confidence, applicability, correctness, and ranking provenance.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DecisionEvidenceBreakdown {
    pub raw_lexical_alignment: f64,
    pub raw_semantic_compatibility: f64,
    #[serde(default)]
    pub applicability_prob: Option<f64>,
    #[serde(default)]
    pub selected_correctness_prob: Option<f64>,
    #[serde(default)]
    pub calibrated_confidence: Option<f64>,
    pub uncalibrated_evidence_strength: f64,
    pub confidence_source: String,
    #[serde(default)]
    pub raw_semantic_top_label: Option<String>,
    pub raw_semantic_margin: f64,
    pub selected_margin: f64,
    pub selected_differs_from_raw_semantic: bool,
    pub structural_guard_rechecked_selected: bool,
    #[serde(default)]
    pub structural_detail: Option<String>,
    #[serde(default)]
    pub route_mode: Option<String>,
}

/// Full outcome of evaluating a candidate set with `SemanticCompilerModel`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticChoiceOutcome {
    pub choice: Option<String>,
    pub abstained: bool,
    pub reason: String,
    pub confidence: f64,
    pub margin: f64,
    pub missing_candidate: bool,
    pub ambiguous: bool,
    pub ranking: Vec<SemanticScoredCandidate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raw_ranking: Vec<SemanticScoredCandidate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_evidence: Option<DecisionEvidenceBreakdown>,
}

#[derive(Debug, Clone)]
pub struct SemanticUnit {
    pub token: String,
    pub stem: String,
    pub negated: bool,
    pub weight: f32,
}

#[derive(Debug, Clone)]
pub struct ExtractedText {
    pub normalized: String,
    pub active_clause: String,
    pub raw_units: Vec<SemanticUnit>,
    pub masked_units: Vec<SemanticUnit>,
    pub bigrams: BTreeSet<String>,
    pub char4: BTreeSet<String>,
    pub concepts: BTreeSet<&'static str>,
    pub is_cmd_negated: bool,
    pub is_outcome_neg: bool,
    pub is_quoted_or_hypothetical: bool,
    pub has_clause_negation: bool,
    pub action: Option<&'static str>,
    pub target: Option<&'static str>,
    pub scope: Option<&'static str>,
}

const STOPWORDS: &[&str] = &[
    "a", "an", "the", "of", "to", "in", "on", "for", "and", "or", "is", "are", "was", "were", "be",
    "been", "being", "has", "have", "had", "that", "this", "it", "its", "with", "my", "me", "i",
    "you", "your", "we", "our", "they", "their", "them", "she", "he", "his", "her", "as", "by",
    "at", "from", "about", "into", "if", "when", "where", "how", "what", "which", "who", "why",
    "would", "could", "should", "can", "will", "just", "now", "here", "there", "please", "pls",
    "o", "os", "um", "uma", "uns", "umas", "de", "da", "do", "das", "dos", "em", "na", "no", "nas",
    "nos", "para", "pra", "por", "e", "ou", "com", "meu", "minha", "meus", "minhas", "seu", "sua",
    "que", "se", "como", "onde", "qual", "quais", "quem", "isso", "isto", "esse", "essa", "este",
    "esta", "eu", "voce", "ele", "ela", "nos", "eles", "elas", "foi", "sao", "ser", "ter", "esta",
    "estao", "ja", "ainda", "mais", "muito",
];

const GENERIC_FRAMING: &[&str] = &[
    "customer",
    "customers",
    "client",
    "clients",
    "cliente",
    "clientes",
    "user",
    "users",
    "usuario",
    "usuarios",
    "person",
    "pessoa",
    "someone",
    "alguem",
    "wants",
    "want",
    "asks",
    "ask",
    "asking",
    "request",
    "requests",
    "requested",
    "reports",
    "report",
    "needs",
    "need",
    "quer",
    "pede",
    "solicita",
    "deseja",
    "precisa",
    "relata",
    "informa",
    "question",
    "inquiry",
    "help",
    "ajuda",
    "issue",
    "problem",
    "problema",
];

const CLAUSE_NEGATORS: &[&str] = &[
    "no", "not", "never", "neither", "nor", "without", "dont", "don't", "cannot", "cant", "can't",
    "didnt", "didn't", "doesnt", "doesn't", "wont", "won't", "isnt", "isn't", "arent", "aren't",
    "wasnt", "wasn't", "havent", "haven't", "hasnt", "hasn't", "nao", "nunca", "jamais", "nem",
    "sem",
];

pub(crate) const KEEP_MARKERS: &[&str] = &[
    "keep",
    "intact",
    "remain",
    "remains",
    "active",
    "continue",
    "continuing",
    "preserve",
    "untouched",
    "retain",
    "leave",
    "mantenha",
    "manter",
    "intacta",
    "intacto",
    "ativo",
    "ativa",
    "permanecer",
    "seguir",
    "inalterado",
];

pub(crate) const MISSING_NEGATIVE_MARKERS: &[&str] = &[
    "missing",
    "absent",
    "never",
    "not",
    "no",
    "failed",
    "fail",
    "denied",
    "declined",
    "blocked",
    "unable",
    "cannot",
    "cant",
    "late",
    "delayed",
    "overdue",
    "stuck",
    "unpaid",
    "unrecognized",
    "unrecognised",
    "lost",
    "nao",
    "nunca",
    "ausente",
    "faltando",
    "falha",
    "negado",
    "recusado",
    "bloqueado",
    "atrasado",
    "atrasada",
    "pendente",
    "perdido",
    "extraviado",
    "sem",
];

fn hash_str(s: &str) -> u64 {
    let mut h = FNV_OFFSET;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

pub fn text_digest(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher
        .finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Lightweight deterministic stemmer covering common EN + PT-BR inflections.
pub fn stem_en_pt(token: &str) -> String {
    let len = token.len();
    if len <= 4 {
        return token.to_string();
    }
    for (suffix, repl) in [
        ("ments", ""),
        ("mento", ""),
        ("mente", ""),
        ("ations", "at"),
        ("ation", "at"),
        ("ando", "ar"),
        ("endo", "er"),
        ("indo", "ir"),
        ("coes", "cao"),
        ("ings", ""),
        ("ing", ""),
        ("ies", "y"),
        ("ied", "y"),
        ("ado", ""),
        ("ada", ""),
        ("ido", ""),
        ("ida", ""),
        ("ed", ""),
        ("es", ""),
        ("ly", ""),
    ] {
        if let Some(stem) = token.strip_suffix(suffix) {
            if stem.len() + repl.len() >= 4 {
                return format!("{stem}{repl}");
            }
        }
    }
    if len > 5 && token.ends_with('s') && !token.ends_with("ss") {
        return token[..len - 1].to_string();
    }
    token.to_string()
}

/// Improved EN + PT-BR deterministic morphological stemmer for V9.2 (adds regular pluralization
/// without perturbing V9.0/V9.1 frozen baseline tokenization).
pub fn stem_en_pt_v92(token: &str) -> String {
    let len = token.len();
    if len <= 3 {
        return token.to_string();
    }
    for (suffix, repl) in [
        ("ments", ""),
        ("mento", ""),
        ("mente", ""),
        ("ations", "at"),
        ("ation", "at"),
        ("ando", "ar"),
        ("endo", "er"),
        ("indo", "ir"),
        ("coes", "cao"),
        ("soes", "sao"),
        ("toes", "tao"),
        ("loes", "lao"),
        ("roes", "rao"),
        ("aes", "ao"),
        ("gens", "gem"),
        ("vens", "vem"),
        ("ais", "al"),
        ("eis", "el"),
        ("ois", "ol"),
        ("ings", ""),
        ("ing", ""),
        ("ies", "y"),
        ("ied", "y"),
        ("ches", "ch"),
        ("shes", "sh"),
        ("sses", "ss"),
        ("xes", "x"),
        ("ado", ""),
        ("ada", ""),
        ("ido", ""),
        ("ida", ""),
        ("ed", ""),
        ("ly", ""),
    ] {
        if let Some(stem) = token.strip_suffix(suffix) {
            if stem.len() + repl.len() >= 3 {
                return format!("{stem}{repl}");
            }
        }
    }
    if len >= 4
        && token.ends_with('s')
        && !token.ends_with("ss")
        && !token.ends_with("is")
        && !token.ends_with("us")
        && !matches!(
            token,
            "pais" | "mes" | "yes" | "his" | "has" | "was" | "does" | "goes"
        )
    {
        return token[..len - 1].to_string();
    }
    token.to_string()
}

fn canonical_target(tok: &str) -> Option<&'static str> {
    match tok {
        "card" | "cards" | "plastic" | "credit" | "debit" | "visa" | "mastercard" | "cartao"
        | "cartoes" | "credito" | "debito" => Some("card"),
        "transfer" | "transfers" | "wire" | "wires" | "remittance" | "pix" | "ted" | "doc"
        | "iban" | "transferencia" | "transferencias" | "remessa" | "envio" => Some("transfer"),
        "account" | "accounts" | "profile" | "checking" | "membership" | "conta" | "contas"
        | "perfil" | "cadastro" => Some("account"),
        "subscription" | "subscriptions" | "plan" | "tier" | "assinatura" | "plano" => {
            Some("subscription")
        }
        "refund" | "refunds" | "reimbursement" | "payback" | "chargeback" | "estorno"
        | "reembolso" => Some("refund"),
        "order" | "orders" | "purchase" | "parcel" | "package" | "box" | "shipment"
        | "delivery" | "item" | "pedido" | "pedidos" | "compra" | "pacote" | "encomenda"
        | "entrega" => Some("order"),
        "address" | "street" | "zip" | "destination" | "endereco" | "rua" | "cep" | "destino" => {
            Some("address")
        }
        "password" | "passcode" | "pin" | "login" | "credential" | "credentials" | "senha"
        | "autenticacao" => Some("password"),
        "luggage" | "baggage" | "suitcase" | "bag" | "bags" | "mala" | "bagagem" => Some("baggage"),
        "flight" | "airline" | "plane" | "voo" => Some("flight"),
        "hotel" | "room" | "reservation" | "booking" | "reserva" | "diaria" => Some("reservation"),
        "prescription" | "medication" | "medicine" | "receita" | "remedio" | "medicamento" => {
            Some("prescription")
        }
        "fee" | "charge" | "surcharge" | "tax" | "tariff" | "tarifa" | "taxa" | "cobranca"
        | "imposto" => Some("fee"),
        "deductible" | "franquia" | "coparticipacao" => Some("deductible"),
        "toll" | "transponder" | "pedagio" | "tag" => Some("toll"),
        "charger" | "ev" | "eletroposto" | "carregador" => Some("ev_charger"),
        "transcript" | "diploma" | "historico" => Some("transcript"),
        "roaming" => Some("roaming"),
        "nda" | "confidencialidade" | "sigilo" => Some("nda"),
        "hidrometro" => Some("water_meter"),
        _ => None,
    }
}

fn canonical_action_ext(tok: &str) -> Option<&'static str> {
    match tok {
        "cancel" | "canceled" | "cancelled" | "cancelling" | "abort" | "halt" | "stop"
        | "close" | "terminate" | "destroy" | "cancelar" | "cancele" | "abortar" | "encerrar"
        | "encerre" | "fechar" | "feche" | "fexe" | "inutilizar" | "excluir" | "exclua" => {
            Some("cancel_close")
        }
        "freeze" | "froze" | "frozen" | "pause" | "lock" | "hold" | "disable" | "block"
        | "blocked" | "trava" | "travar" | "pausar" | "pausa" | "congelar" | "congele"
        | "bloquear" | "bloqueie" | "desativar" => Some("pause_freeze"),
        "keep" | "preserve" | "maintain" | "retain" | "leave" | "mantenha" | "manter" => {
            Some("keep_active")
        }
        "change" | "edit" | "update" | "modify" | "redirect" | "shift" | "push" | "alterar"
        | "altere" | "mudar" | "corrigir" | "corrija" | "atualizar" | "redirecione" | "adiar" => {
            Some("modify_update")
        }
        "refund" | "reimburse" | "payback" | "estornar" | "reembolsar" | "devolver" => {
            Some("refund")
        }
        "export" | "download" | "baixar" | "exportar" | "extrair" => Some("export"),
        "upgrade" | "raise" | "bump" | "increase" | "aumentar" | "elevar" | "eleve" => {
            Some("increase")
        }
        "lower" | "reduce" | "reduzir" | "reduza" => Some("decrease"),
        "renew" | "refill" | "renovar" | "renove" | "prorrogar" | "prorrogue" => Some("renew"),
        "fix" | "repair" | "reparo" | "consertar" | "conserte" => Some("repair"),
        "reschedule" | "postpone" | "remarcar" | "reagendar" => Some("reschedule"),
        "reserve" | "book" | "reservar" | "agendar" => Some("reserve"),
        _ => None,
    }
}

fn detect_scope(norm: &str) -> Option<&'static str> {
    for kw in [
        "temporary",
        "temporarily",
        "briefly",
        "until tomorrow",
        "for now",
        "for tonight",
        "temporaria",
        "temporariamente",
        "por ora",
        "ate amanha",
        "so ate",
    ] {
        if norm.contains(kw) {
            return Some("temporary");
        }
    }
    for kw in [
        "permanent",
        "permanently",
        "forever",
        "never again",
        "permanente",
        "permanentemente",
        "em definitivo",
        "para sempre",
        "jamais volte",
    ] {
        if norm.contains(kw) {
            return Some("permanent");
        }
    }
    None
}

fn build_units(
    norm_src: &str,
    active_clause: &str,
    is_outcome_neg: bool,
    v92_stemming: bool,
) -> Vec<SemanticUnit> {
    let raw_words: Vec<&str> = norm_src
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .take(MAX_TOKENS_PER_TEXT)
        .collect();
    let has_contrast = !active_clause.is_empty() && active_clause != norm_src;
    let active_words: BTreeSet<&str> = if has_contrast {
        active_clause
            .split(|c: char| !c.is_alphanumeric() && c != '\'')
            .filter(|w| !w.is_empty())
            .collect()
    } else {
        BTreeSet::new()
    };

    let mut units = Vec::with_capacity(raw_words.len());
    let mut neg_ttl: usize = 0;
    for w in raw_words {
        let stripped = w.trim_matches('\'');
        if CLAUSE_NEGATORS.contains(&stripped) {
            neg_ttl = 4;
            // Preserve negation tokens for outcome negation & explicit phrase polarity.
            units.push(SemanticUnit {
                token: stripped.to_string(),
                stem: stripped.to_string(),
                negated: false,
                weight: 0.9,
            });
            continue;
        }
        if matches!(w, "but" | "mas" | "instead" | "rather" | "not" | "," | ";") {
            neg_ttl = neg_ttl.min(1);
        }
        if stripped.len() < 2 || STOPWORDS.contains(&stripped) {
            neg_ttl = neg_ttl.saturating_sub(1);
            continue;
        }
        let stem = if v92_stemming {
            stem_en_pt_v92(stripped)
        } else {
            stem_en_pt(stripped)
        };
        let mut weight = if GENERIC_FRAMING.contains(&stripped) {
            0.25
        } else {
            1.0
        };
        if has_contrast && !active_words.contains(w) {
            weight *= 0.35;
        }
        let negated = !is_outcome_neg && neg_ttl > 0;
        neg_ttl = neg_ttl.saturating_sub(1);
        units.push(SemanticUnit {
            token: stripped.to_string(),
            stem,
            negated,
            weight,
        });
    }
    units
}

fn is_pii_or_id_token(cleaned: &str) -> bool {
    let lower = cleaned.to_lowercase();
    if lower.contains('@') || lower.starts_with("http") || lower.starts_with("www.") {
        return true;
    }
    let digits = cleaned.chars().filter(|c| c.is_ascii_digit()).count();
    let alpha = cleaned.chars().filter(|c| c.is_ascii_alphabetic()).count();
    digits >= 5 || (digits >= 1 && alpha >= 1 && cleaned.contains('-'))
}

fn mask_query_pii_preserving_domain_terms(raw: &str) -> String {
    let masked = mask_entities_selective(raw);
    let raw_words: Vec<&str> = raw.split_whitespace().collect();
    let mask_words: Vec<&str> = masked.split_whitespace().collect();
    if raw_words.len() != mask_words.len() {
        return masked;
    }
    let mut out = Vec::with_capacity(raw_words.len());
    for (rw, mw) in raw_words.iter().zip(mask_words.iter()) {
        let cleaned = rw.trim_matches(|c: char| ".,;:!?()[]{}\"'".contains(c));
        // Preserve alphabetical capitalized domain nouns/acronyms (`Google`, `Pay`, `ATM`, `TED`,
        // `PIX`, `PDF`, `CSV`, `PIN`) while keeping true PII/numeric/identifier redactions.
        if *mw == "ent"
            && !cleaned.is_empty()
            && !is_pii_or_id_token(cleaned)
            && cleaned.chars().all(|c| c.is_alphabetic())
        {
            out.push(cleaned.to_string());
        } else {
            out.push((*mw).to_string());
        }
    }
    out.join(" ")
}

/// Extract normalized lexical, subword, polarity, and action/target representations.
pub fn extract_text_features(raw: &str) -> ExtractedText {
    extract_text_features_inner(raw, false)
}

/// Extract V9.2 text features using expanded EN/PT-BR regular morphological stemming.
pub fn extract_text_features_v92(raw: &str) -> ExtractedText {
    extract_text_features_inner(raw, true)
}

fn extract_text_features_inner(raw: &str, v92_stemming: bool) -> ExtractedText {
    let repr = extract_intent_representation(raw);
    let norm = repr.normalized_text.clone();
    let masked_norm = fold_text(&mask_query_pii_preserving_domain_terms(raw));
    let is_outcome_neg = repr.polarity == IntentPolarity::OutcomeNegationReport;
    let is_cmd_negated = repr.polarity == IntentPolarity::ActionNegated;

    let raw_units = build_units(&norm, &repr.active_clause, is_outcome_neg, v92_stemming);
    let masked_units = build_units(
        &masked_norm,
        &repr.active_clause,
        is_outcome_neg,
        v92_stemming,
    );

    let words_vec: Vec<&str> = raw_units.iter().map(|u| u.token.as_str()).collect();
    let mut bigrams = BTreeSet::new();
    for pair in words_vec.windows(2) {
        bigrams.insert(format!("{}_{}", pair[0], pair[1]));
    }

    let chars: Vec<char> = norm.chars().collect();
    let mut char4 = BTreeSet::new();
    if chars.len() >= 4 {
        for win in chars.windows(4).take(192) {
            char4.insert(win.iter().collect());
        }
    }

    let concepts = concept_lexicon::concepts(raw);
    let has_clause_negation =
        !is_outcome_neg && words_vec.iter().any(|w| CLAUSE_NEGATORS.contains(w));

    // Focus action & target lookup on the active clause first when contrastive!
    let focus_slice = if !repr.active_clause.is_empty() {
        repr.active_clause.as_str()
    } else {
        norm.as_str()
    };
    let focus_words: Vec<&str> = focus_slice
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let mut action = None;
    let mut target = None;
    for (i, w) in focus_words.iter().enumerate() {
        let local_neg = focus_words[i.saturating_sub(3)..i]
            .iter()
            .any(|pw| CLAUSE_NEGATORS.contains(pw));
        if action.is_none() {
            if let Some(a) = canonical_action_ext(w) {
                if !local_neg || a == "keep_active" {
                    action = Some(a);
                }
            }
        }
        if target.is_none() {
            if let Some(t) = canonical_target(w) {
                if !local_neg {
                    target = Some(t);
                }
            }
        }
    }
    if action.is_none() {
        if let Some(ref a) = repr.action {
            action = canonical_action_ext(a);
        }
    }
    if target.is_none() {
        if let Some(ref t) = repr.target {
            target = canonical_target(t);
        }
    }

    ExtractedText {
        normalized: norm.clone(),
        active_clause: repr.active_clause,
        raw_units,
        masked_units,
        bigrams,
        char4,
        concepts,
        is_cmd_negated,
        is_outcome_neg,
        is_quoted_or_hypothetical: repr.is_quoted_or_hypothetical,
        has_clause_negation,
        action,
        target,
        scope: detect_scope(&norm),
    }
}

pub(crate) fn l2_normalize_slice(v: &mut [f32]) {
    let norm_sq: f32 = v.iter().map(|x| x * x).sum();
    if norm_sq > 1e-12 {
        let inv = norm_sq.sqrt().recip();
        for x in v.iter_mut() {
            *x *= inv;
        }
    }
}

pub(crate) fn dot_slice(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

pub(crate) fn apply_linear_norm(mat: &[f32], bias: &[f32], input: &[f32], dim: usize) -> Vec<f32> {
    if mat.len() != dim * dim || bias.len() != dim || input.len() != dim {
        return input.to_vec();
    }
    let mut out = bias.to_vec();
    for (row, out_v) in out.iter_mut().enumerate() {
        let off = row * dim;
        *out_v += dot_slice(&mat[off..off + dim], input);
    }
    l2_normalize_slice(&mut out);
    out
}

pub(crate) fn extract_token_subword_buckets(token: &str, buckets: usize) -> Vec<usize> {
    let wrapped = format!("^{token}$");
    let chars: Vec<char> = wrapped.chars().collect();
    let mut out = Vec::new();
    for n in [3usize, 4, 5] {
        if chars.len() >= n {
            for win in chars.windows(n) {
                let s: String = win.iter().collect();
                out.push((hash_str(&s) as usize) % buckets.max(1));
            }
        }
    }
    if out.is_empty() && buckets > 0 {
        out.push((hash_str(token) as usize) % buckets);
    }
    out
}

pub(crate) fn encode_sparse_role_features(
    query: &ExtractedText,
    cand: &ExtractedText,
    cand_doc_freq: &HashMap<&str, f32>,
    doc_count: f32,
) -> (f64, f64, f64, f64, f64, f64) {
    let q_stems: BTreeSet<&str> = query.raw_units.iter().map(|u| u.stem.as_str()).collect();
    let q_toks: BTreeSet<&str> = query.raw_units.iter().map(|u| u.token.as_str()).collect();
    let mut c_hit_w = 0.0f64;
    let mut c_tot_w = 0.0f64;
    for u in &cand.raw_units {
        let df = *cand_doc_freq.get(u.token.as_str()).unwrap_or(&1.0);
        let idf = ((doc_count / df).ln().max(0.0) + 0.5) * u.weight;
        c_tot_w += idf as f64;
        if q_toks.contains(u.token.as_str()) || q_stems.contains(u.stem.as_str()) {
            c_hit_w += idf as f64;
        }
    }
    let rec = c_hit_w / c_tot_w.max(1e-6);

    let c_stems: BTreeSet<&str> = cand.raw_units.iter().map(|u| u.stem.as_str()).collect();
    let c_toks: BTreeSet<&str> = cand.raw_units.iter().map(|u| u.token.as_str()).collect();
    let mut q_hit_w = 0.0f64;
    let mut q_tot_w = 0.0f64;
    for u in &query.masked_units {
        let df = *cand_doc_freq.get(u.token.as_str()).unwrap_or(&1.0);
        let idf = ((doc_count / df).ln().max(0.0) + 0.5) * u.weight;
        q_tot_w += idf as f64;
        if c_toks.contains(u.token.as_str()) || c_stems.contains(u.stem.as_str()) {
            q_hit_w += idf as f64;
        }
    }
    let prec = q_hit_w / q_tot_w.max(1e-6);
    let f1 = if rec + prec > 1e-9 {
        2.0 * rec * prec / (rec + prec)
    } else {
        0.0
    };

    let ch_inter = query.char4.intersection(&cand.char4).count() as f64;
    let char4_dice = if query.char4.is_empty() || cand.char4.is_empty() {
        0.0
    } else {
        2.0 * ch_inter / (query.char4.len() + cand.char4.len()) as f64
    };

    let bg_inter = query.bigrams.intersection(&cand.bigrams).count() as f64;
    let bg_uni = query.bigrams.len() + cand.bigrams.len() - bg_inter as usize;
    let bigram_j = if bg_uni == 0 {
        0.0
    } else {
        bg_inter / bg_uni as f64
    };

    let co_inter = query.concepts.intersection(&cand.concepts).count() as f64;
    let co_uni = query.concepts.len() + cand.concepts.len() - co_inter as usize;
    let concept_j = if co_uni == 0 {
        0.0
    } else {
        co_inter / co_uni as f64
    };

    (rec, prec, f1, char4_dice, bigram_j, concept_j)
}

/// Greedy longest-match subword piece segmentation across distilled teacher vocabulary pieces.
///
/// Mirrors WordPiece / SentencePiece continuation prefixes (`##sub` after position 0) so
/// OOV domain compounds (e.g. `luggage`, `vaccines`, `suitcase`) compose out of distilled subwords.
pub(crate) fn greedy_subword_piece_ids(
    token: &str,
    vocab_lookup: &HashMap<String, usize>,
) -> Vec<(usize, f32)> {
    if token.len() < 3 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut cont_buf = String::with_capacity(token.len() + 2);
    if token.is_ascii() {
        let len = token.len();
        let mut i = 0usize;
        while i < len && out.len() < 6 {
            let max_end = (i + 12).min(len);
            let mut matched = false;
            let mut end = max_end;
            while end >= i + 2 {
                let sub = &token[i..end];
                let plen = ((end - i) as f32).sqrt();
                if i > 0 {
                    cont_buf.clear();
                    cont_buf.push_str("##");
                    cont_buf.push_str(sub);
                    if let Some(&pid) = vocab_lookup.get(cont_buf.as_str()) {
                        out.push((pid, plen));
                        i = end;
                        matched = true;
                        break;
                    }
                }
                if let Some(&pid) = vocab_lookup.get(sub) {
                    out.push((pid, plen));
                    i = end;
                    matched = true;
                    break;
                }
                end -= 1;
            }
            if !matched {
                i += 1;
            }
        }
        return out;
    }

    let char_starts: Vec<usize> = token.char_indices().map(|(idx, _)| idx).collect();
    if char_starts.len() < 3 {
        return Vec::new();
    }
    let mut ci = 0usize;
    let total_chars = char_starts.len();
    while ci < total_chars && out.len() < 6 {
        let start_byte = char_starts[ci];
        let max_end_ci = (ci + 12).min(total_chars);
        let mut matched = false;
        let mut end_ci = max_end_ci;
        while end_ci >= ci + 2 {
            let end_byte = if end_ci == total_chars {
                token.len()
            } else {
                char_starts[end_ci]
            };
            let sub = &token[start_byte..end_byte];
            let piece_len = ((end_ci - ci) as f32).sqrt();
            if ci > 0 {
                cont_buf.clear();
                cont_buf.push_str("##");
                cont_buf.push_str(sub);
                if let Some(&pid) = vocab_lookup.get(cont_buf.as_str()) {
                    out.push((pid, piece_len));
                    ci = end_ci;
                    matched = true;
                    break;
                }
            }
            if let Some(&pid) = vocab_lookup.get(sub) {
                out.push((pid, piece_len));
                ci = end_ci;
                matched = true;
                break;
            }
            end_ci -= 1;
        }
        if !matched {
            ci += 1;
        }
    }
    out
}

pub(crate) fn sigmoid(z: f64) -> f64 {
    let zc = z.clamp(-40.0, 40.0);
    1.0 / (1.0 + (-zc).exp())
}

type UnitTokenVec = (Vec<f32>, f32, bool);
type EncodedTextVecs = (Vec<f32>, Vec<f32>, Vec<UnitTokenVec>);

struct QueryPairContext<'a> {
    ext: &'a ExtractedText,
    pooled: &'a [f32],
    asym: &'a [f32],
    active_asym: Option<&'a [f32]>,
    toks: &'a [UnitTokenVec],
}

/// Pool-normalized Top-1 open-world score combining raw logit, Top-1 vs Top-2 margin,
/// pool Z-score across candidate descriptions, and max semantic/lexical support.
fn compute_open_world_raw(
    ranked: &[SemanticScoredCandidate],
    cal: &SemanticCalibration,
) -> (f64, f64) {
    let best = &ranked[0];
    let second_logit = ranked
        .get(1)
        .map(|c| c.raw_logit)
        .unwrap_or(best.raw_logit - 1.0);
    let (mean_z, std_z) = if ranked.len() >= 3 {
        let n = ranked.len() as f64;
        let m = ranked.iter().map(|c| c.raw_logit).sum::<f64>() / n;
        let v = ranked
            .iter()
            .map(|c| (c.raw_logit - m).powi(2))
            .sum::<f64>()
            / n;
        // Variance floor prevents small N=3..8 pools from inflating z-scores arbitrarily.
        (m, (v + 0.25).sqrt())
    } else {
        (0.0, 1.0)
    };
    let z_margin = (best.raw_logit - second_logit).clamp(-3.0, 4.0);
    let z_pool = if ranked.len() >= 3 {
        ((best.raw_logit - mean_z) / std_z).clamp(-3.0, 4.0)
    } else {
        0.0
    };
    let max_support = best
        .dense_cosine
        .max(best.maxsim_coverage)
        .max(best.lexical_support);
    let ow_raw = best.raw_logit
        + cal.w_margin * z_margin
        + cal.w_zscore * z_pool
        + cal.w_support * max_support;
    (ow_raw, max_support)
}

impl SemanticCompilerModel {
    /// Dequantized unit representation for a single extracted unit + IDF weight.
    pub(crate) fn lookup_unit_vec(&self, unit: &SemanticUnit, out: &mut [f32]) -> f32 {
        let dim = self.spec.dim;
        out.fill(0.0);
        if dim == 0 {
            return 1.0;
        }
        let mut sub_vec = vec![0.0f32; dim];
        let buckets = self.spec.subword_buckets;
        let sub_ids = extract_token_subword_buckets(&unit.token, buckets);
        if !self.subword_q.is_empty() && buckets > 0 {
            for b in &sub_ids {
                let scale = self.spec.subword_scales[*b];
                if scale == 0.0 {
                    continue;
                }
                let base = b * dim;
                for (d, dst) in sub_vec.iter_mut().enumerate() {
                    *dst += (self.subword_q[base + d] as f32) * scale;
                }
            }
            l2_normalize_slice(&mut sub_vec);
        }

        let vocab_hit = self
            .vocab_lookup
            .get(&unit.token)
            .copied()
            .map(|id| (id, 0.85f32))
            .or_else(|| {
                self.vocab_lookup
                    .get(&unit.stem)
                    .copied()
                    .map(|id| (id, 0.70f32))
            });

        let mut idf = 1.0f32;
        if let Some((id, alpha)) = vocab_hit {
            idf = self.spec.vocab_idf[id];
            let scale = self.spec.vocab_scales[id];
            if scale > 0.0 {
                let base = id * dim;
                for (d, dst) in out.iter_mut().enumerate() {
                    *dst = (self.vocab_q[base + d] as f32) * scale;
                }
                l2_normalize_slice(out);
                for (d, dst) in out.iter_mut().enumerate() {
                    *dst = alpha * *dst + (1.0 - alpha) * sub_vec[d];
                }
                l2_normalize_slice(out);
            } else {
                out.copy_from_slice(&sub_vec);
            }
        } else {
            // Greedy longest-match subword piece segmentation across distilled teacher pieces.
            let pieces = greedy_subword_piece_ids(&unit.token, &self.vocab_lookup);
            if !pieces.is_empty() {
                let mut piece_vec = vec![0.0f32; dim];
                for &(pid, pw) in &pieces {
                    let scale = self.spec.vocab_scales[pid];
                    if scale > 0.0 {
                        let base = pid * dim;
                        for (d, dst) in piece_vec.iter_mut().enumerate() {
                            *dst += (self.vocab_q[base + d] as f32) * scale * pw;
                        }
                    }
                }
                l2_normalize_slice(&mut piece_vec);
                for (d, dst) in out.iter_mut().enumerate() {
                    *dst = 0.78 * piece_vec[d] + 0.22 * sub_vec[d];
                }
                l2_normalize_slice(out);
            } else {
                out.copy_from_slice(&sub_vec);
            }
        }
        idf * unit.weight
    }

    fn encode_extracted(&self, ext: &ExtractedText, is_query: bool) -> EncodedTextVecs {
        let dim = self.spec.dim;
        if dim == 0 {
            return (Vec::new(), Vec::new(), Vec::new());
        }
        let units = if is_query && !ext.masked_units.is_empty() {
            &ext.masked_units
        } else {
            &ext.raw_units
        };
        let mut pooled = vec![0.0f32; dim];
        let mut tok_vecs = Vec::with_capacity(units.len());
        let mut tmp = vec![0.0f32; dim];
        for u in units {
            let w = self.lookup_unit_vec(u, &mut tmp);
            let sign_w = if u.negated { -0.45 * w } else { w };
            for (d, dst) in pooled.iter_mut().enumerate() {
                *dst += tmp[d] * sign_w;
            }
            tok_vecs.push((tmp.clone(), w, u.negated));
        }
        if self.spec.mean_center.len() == dim {
            l2_normalize_slice(&mut pooled);
            for (d, dst) in pooled.iter_mut().enumerate() {
                *dst -= self.spec.mean_center[d];
            }
        }
        l2_normalize_slice(&mut pooled);
        let asym = if is_query {
            apply_linear_norm(&self.spec.proj_q, &self.spec.proj_q_bias, &pooled, dim)
        } else {
            apply_linear_norm(&self.spec.proj_c, &self.spec.proj_c_bias, &pooled, dim)
        };
        (pooled, asym, tok_vecs)
    }

    /// Encode query into an L2-normalized dense pooled CPU vector (pre-V9.5 fallback path).
    pub fn encode_pooled_query(&self, text: &str) -> Vec<f32> {
        let ext = extract_text_features_v92(text);
        self.encode_extracted(&ext, true).0
    }

    /// Encode candidate description into an L2-normalized dense pooled CPU vector (pre-V9.5 fallback path).
    pub fn encode_pooled_candidate(&self, text: &str) -> Vec<f32> {
        let ext = extract_text_features_v92(text);
        self.encode_extracted(&ext, false).0
    }

    fn compute_pair_features(
        &self,
        q_ctx: &QueryPairContext<'_>,
        c: &ExtractedText,
        cand_df: &HashMap<&str, f32>,
        doc_count: f32,
    ) -> ([f64; NUM_PAIRWISE_FEATURES], f64) {
        let QueryPairContext {
            ext: q,
            pooled: q_pooled,
            asym: q_asym,
            active_asym: q_active_asym,
            toks: q_toks,
        } = *q_ctx;
        let mut phi = [0.0f64; NUM_PAIRWISE_FEATURES];
        let (c_pooled, c_asym, c_toks) = self.encode_extracted(c, false);

        let dim = self.spec.dim;
        let mut dense_cos = 0.0f64;
        let mut asym_cos = 0.0f64;
        let mut cand_maxsim = 0.0f64;
        let mut query_maxsim = 0.0f64;
        let mut active_asym_cos = 0.0f64;
        let mut hadamard_term = 0.0f64;

        if dim > 0 {
            dense_cos = dot_slice(q_pooled, &c_pooled) as f64;
            asym_cos = dot_slice(q_asym, &c_asym) as f64;
            active_asym_cos = match q_active_asym {
                Some(qa) => dot_slice(qa, &c_asym) as f64,
                None => asym_cos,
            };
            if self.spec.hadamard_weights.len() == dim {
                for d in 0..dim {
                    hadamard_term += (self.spec.hadamard_weights[d] * q_asym[d] * c_asym[d]) as f64;
                }
            }

            if !q_toks.is_empty() && !c_toks.is_empty() {
                let mut c_sum = 0.0f64;
                let mut c_w_sum = 0.0f64;
                for (cv, cw, cneg) in &c_toks {
                    let mut best = -1.0f32;
                    for (qv, _, qneg) in q_toks {
                        let raw_d = dot_slice(qv, cv);
                        let eff = if *qneg != *cneg { -0.55 * raw_d } else { raw_d };
                        if eff > best {
                            best = eff;
                        }
                    }
                    c_sum += (*cw as f64) * (best.max(-1.0) as f64);
                    c_w_sum += *cw as f64;
                }
                cand_maxsim = c_sum / c_w_sum.max(1e-6);

                let mut q_sum = 0.0f64;
                let mut q_w_sum = 0.0f64;
                for (qv, qw, qneg) in q_toks {
                    let mut best = -1.0f32;
                    for (cv, _, cneg) in &c_toks {
                        let raw_d = dot_slice(qv, cv);
                        let eff = if *qneg != *cneg { -0.55 * raw_d } else { raw_d };
                        if eff > best {
                            best = eff;
                        }
                    }
                    q_sum += (*qw as f64) * (best.max(-1.0) as f64);
                    q_w_sum += *qw as f64;
                }
                query_maxsim = q_sum / q_w_sum.max(1e-6);
            }
        }

        let maxsim_f1 = if cand_maxsim > 0.0 && query_maxsim > 0.0 {
            2.0 * cand_maxsim * query_maxsim / (cand_maxsim + query_maxsim)
        } else {
            cand_maxsim.min(query_maxsim)
        };

        let (sp_rec, sp_prec, sp_f1, char4_dice, bigram_j, concept_j) =
            encode_sparse_role_features(q, c, cand_df, doc_count);

        let c_is_keep = c
            .raw_units
            .iter()
            .any(|u| KEEP_MARKERS.contains(&u.token.as_str()));
        let c_is_neg_state = c
            .raw_units
            .iter()
            .any(|u| MISSING_NEGATIVE_MARKERS.contains(&u.token.as_str()));
        let cmd_neg_conflict = if q.is_cmd_negated && !c_is_keep && !c.has_clause_negation {
            1.0
        } else {
            0.0
        };
        let clause_neg_mismatch = if !q.is_outcome_neg
            && (q.has_clause_negation != c.has_clause_negation)
            && !c_is_keep
        {
            1.0
        } else {
            0.0
        };
        let outcome_neg_match = if q.is_outcome_neg && c_is_neg_state {
            1.0
        } else {
            0.0
        };

        let (action_match, action_conflict) = match (q.action, c.action) {
            (Some(qa), Some(ca)) => {
                if qa == ca {
                    (1.0, 0.0)
                } else {
                    (0.0, 1.0)
                }
            }
            _ => (0.0, 0.0),
        };
        let (target_match, target_conflict) = match (q.target, c.target) {
            (Some(qt), Some(ct)) => {
                if qt == ct {
                    (1.0, 0.0)
                } else {
                    (0.0, 1.0)
                }
            }
            _ => (0.0, 0.0),
        };
        let scope_conflict = match (q.scope, c.scope) {
            (Some(qs), Some(cs)) if qs != cs => 1.0,
            _ => 0.0,
        };
        let quoted_flag = if q.is_quoted_or_hypothetical {
            1.0
        } else {
            0.0
        };
        let len_ratio = ((q.raw_units.len() as f64 + 1.0) / (c.raw_units.len() as f64 + 1.0)).ln();

        phi[0] = dense_cos;
        phi[1] = asym_cos;
        phi[2] = cand_maxsim;
        phi[3] = query_maxsim;
        phi[4] = maxsim_f1;
        phi[5] = cand_maxsim.max(sp_rec);
        phi[6] = sp_rec;
        phi[7] = sp_prec;
        phi[8] = sp_f1;
        phi[9] = char4_dice;
        phi[10] = bigram_j;
        phi[11] = concept_j;
        phi[12] = cmd_neg_conflict;
        phi[13] = clause_neg_mismatch;
        phi[14] = outcome_neg_match;
        phi[15] = action_match;
        phi[16] = action_conflict;
        phi[17] = target_match;
        phi[18] = target_conflict;
        phi[19] = scope_conflict;
        phi[20] = quoted_flag;
        phi[21] = active_asym_cos;
        phi[22] = asym_cos.max(cand_maxsim);
        phi[23] = len_ratio.clamp(-2.5, 2.5);

        (phi, hadamard_term)
    }

    pub fn score_pair_logit(&self, phi: &[f64; NUM_PAIRWISE_FEATURES], hadamard: f64) -> f64 {
        let mut z = self.spec.head_bias as f64 + hadamard;
        for (w, x) in self.spec.head_weights.iter().zip(phi.iter()) {
            z += (*w as f64) * *x;
        }
        z / self.spec.logit_temp.max(0.1) as f64
    }

    /// Rank and make open-world choice decision over arbitrary candidate descriptions.
    pub fn decide(&self, query: &str, candidates: &[(String, String)]) -> SemanticChoiceOutcome {
        if self.spec.repr_version >= REPR_VERSION_V9_5 && self.spec.v95.is_some() {
            return crate::semantic_v95::decide_v95_choice(self, query, candidates);
        }
        if self.spec.repr_version >= REPR_VERSION_V9_4 {
            if let Some(v94) = &self.spec.v94 {
                if v94.choice_policy.is_some() {
                    return crate::semantic_v94::decide_v94_choice(self, query, candidates);
                }
            }
        }
        if self.spec.repr_version >= REPR_VERSION_V9_3 && self.spec.v93.is_some() {
            return crate::semantic_v93::decide_v93(self, query, candidates);
        }
        if self.spec.repr_version >= REPR_VERSION_V9_2 {
            return crate::semantic_v92::decide_v92(self, query, candidates);
        }
        if self.spec.repr_version >= REPR_VERSION_V9_1 {
            return crate::semantic_v91::decide_v91(self, query, candidates);
        }
        if candidates.is_empty() {
            return SemanticChoiceOutcome {
                choice: None,
                abstained: true,
                reason: "no_candidates".to_string(),
                confidence: 0.0,
                margin: 0.0,
                missing_candidate: true,
                ambiguous: false,
                ranking: Vec::new(),
                raw_ranking: Vec::new(),
                decision_evidence: None,
            };
        }

        let q_ext = extract_text_features(query);
        let (q_pooled, q_asym, q_toks) = self.encode_extracted(&q_ext, true);
        let q_active_asym =
            if !q_ext.active_clause.is_empty() && q_ext.active_clause != q_ext.normalized {
                let active_ext = extract_text_features(&q_ext.active_clause);
                Some(self.encode_extracted(&active_ext, true).1)
            } else {
                None
            };

        let c_exts: Vec<ExtractedText> = candidates
            .iter()
            .map(|(_, d)| extract_text_features(d))
            .collect();
        let mut cand_df: HashMap<&str, f32> = HashMap::new();
        for ce in &c_exts {
            let uniq: BTreeSet<&str> = ce.raw_units.iter().map(|u| u.token.as_str()).collect();
            for tok in uniq {
                *cand_df.entry(tok).or_default() += 1.0;
            }
        }
        let doc_count = candidates.len().max(1) as f32;

        // Detect duplicate canonical descriptions cleanly.
        let mut dup_seen: BTreeMap<String, usize> = BTreeMap::new();
        for ce in &c_exts {
            *dup_seen.entry(ce.normalized.clone()).or_default() += 1;
        }
        let has_duplicates = dup_seen.values().any(|&n| n > 1);

        let q_ctx = QueryPairContext {
            ext: &q_ext,
            pooled: &q_pooled,
            asym: &q_asym,
            active_asym: q_active_asym.as_deref(),
            toks: &q_toks,
        };
        let mut raw_logits = Vec::with_capacity(candidates.len());
        let mut phis = Vec::with_capacity(candidates.len());
        let mut binary_probs = Vec::with_capacity(candidates.len());
        for (idx, ce) in c_exts.iter().enumerate() {
            let (phi, hadamard) = self.compute_pair_features(&q_ctx, ce, &cand_df, doc_count);
            let logit = self.score_pair_logit(&phi, hadamard);
            let cal_z = self.spec.calibration.platt_a * logit + self.spec.calibration.platt_b;
            let bprob = sigmoid(cal_z);
            raw_logits.push((idx, logit));
            binary_probs.push(bprob);
            phis.push(phi);
        }

        let max_logit = raw_logits
            .iter()
            .map(|(_, l)| *l)
            .fold(f64::NEG_INFINITY, f64::max);
        let exp_sum: f64 = raw_logits
            .iter()
            .map(|(_, l)| (*l - max_logit).exp())
            .sum::<f64>()
            .max(1e-12);

        let mut ranked: Vec<SemanticScoredCandidate> = c_exts
            .iter()
            .enumerate()
            .map(|(idx, ce)| {
                let logit = raw_logits[idx].1;
                let soft_p = (logit - max_logit).exp() / exp_sum;
                let compat_p = binary_probs[idx];
                let phi = phis[idx];
                // Combine calibrated binary compatibility and listwise softmax competition.
                let score_prob = if candidates.len() > 1 {
                    (0.55 * compat_p + 0.45 * soft_p).clamp(0.0, 1.0)
                } else {
                    compat_p
                };
                let role_penalty = phi[12] + phi[16] + phi[18] + phi[19] + phi[20];
                SemanticScoredCandidate {
                    label: candidates[idx].0.clone(),
                    description_sha256: text_digest(&ce.normalized),
                    raw_logit: logit,
                    compatibility_prob: score_prob,
                    dense_cosine: phi[1],
                    maxsim_coverage: phi[2],
                    lexical_support: phi[5],
                    role_penalty,
                    features: phi,
                }
            })
            .collect();

        ranked.sort_by(|a, b| {
            b.raw_logit
                .total_cmp(&a.raw_logit)
                .then_with(|| a.description_sha256.cmp(&b.description_sha256))
                .then_with(|| a.label.cmp(&b.label))
        });

        let best = &ranked[0];
        let cal = &self.spec.calibration;
        let (ow_raw, max_support) = compute_open_world_raw(&ranked, cal);
        let best_top1_prob = sigmoid(cal.platt_a * ow_raw + cal.platt_b).clamp(0.0, 1.0);
        // Pool-size-invariant Top-1 vs Top-2 pairwise margin (unaffected by N=30 softmax dilution).
        let margin = ranked
            .get(1)
            .map(|c| (sigmoid(best.raw_logit - c.raw_logit) - 0.5).max(0.0))
            .unwrap_or(best_top1_prob);

        let missing_candidate = q_ext.is_quoted_or_hypothetical
            || (q_ext.is_cmd_negated && best.features[12] > 0.5)
            || best_top1_prob < cal.accept_prob
            || max_support < cal.min_raw_support;
        let ambiguous = !missing_candidate && (has_duplicates || margin < cal.min_margin);

        if missing_candidate {
            SemanticChoiceOutcome {
                choice: None,
                abstained: true,
                reason: if q_ext.is_quoted_or_hypothetical {
                    "quoted_or_hypothetical_abstain".to_string()
                } else if q_ext.is_cmd_negated && best.features[12] > 0.5 {
                    "negated_command_conflict".to_string()
                } else {
                    "missing_candidate".to_string()
                },
                confidence: best_top1_prob,
                margin,
                missing_candidate: true,
                ambiguous: false,
                ranking: ranked,
                raw_ranking: Vec::new(),
                decision_evidence: None,
            }
        } else if ambiguous {
            SemanticChoiceOutcome {
                choice: None,
                abstained: true,
                reason: "ambiguous_candidates".to_string(),
                confidence: best_top1_prob,
                margin,
                missing_candidate: false,
                ambiguous: true,
                ranking: ranked,
                raw_ranking: Vec::new(),
                decision_evidence: None,
            }
        } else {
            SemanticChoiceOutcome {
                choice: Some(best.label.clone()),
                abstained: false,
                reason: "semantic_aligned".to_string(),
                confidence: best_top1_prob,
                margin,
                missing_candidate: false,
                ambiguous: false,
                ranking: ranked,
                raw_ranking: Vec::new(),
                decision_evidence: None,
            }
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.spec.dim > MAX_SEMANTIC_DIM {
            bail!("semantic dim {} exceeds {MAX_SEMANTIC_DIM}", self.spec.dim);
        }
        if self.spec.vocab.len() > MAX_SEMANTIC_VOCAB {
            bail!("semantic vocab exceeds {MAX_SEMANTIC_VOCAB}");
        }
        if self.spec.subword_buckets > MAX_SUBWORD_BUCKETS {
            bail!("subword buckets exceed {MAX_SUBWORD_BUCKETS}");
        }
        if self.spec.vocab.len() != self.spec.vocab_idf.len()
            || self.spec.vocab.len() != self.spec.vocab_scales.len()
        {
            bail!("semantic vocab, idf, and scale arrays disagree in length");
        }
        if self.spec.subword_buckets != self.spec.subword_scales.len() {
            bail!("subword bucket count disagrees with scale length");
        }
        if self.vocab_q.len() != self.spec.vocab.len().saturating_mul(self.spec.dim) {
            bail!("vocab int8 table length mismatch");
        }
        if self.subword_q.len() != self.spec.subword_buckets.saturating_mul(self.spec.dim) {
            bail!("subword int8 table length mismatch");
        }
        if self.spec.head_weights.len() != NUM_PAIRWISE_FEATURES {
            bail!("pairwise head weights must have {NUM_PAIRWISE_FEATURES} coefficients");
        }
        if !self.spec.extra_head_weights.is_empty()
            && self.spec.extra_head_weights.len() != NUM_EXTRA_PAIRWISE_FEATURES
        {
            bail!(
                "extra pairwise head weights must have {NUM_EXTRA_PAIRWISE_FEATURES} coefficients"
            );
        }
        let d2 = self.spec.dim.saturating_mul(self.spec.dim);
        for (name, mat) in [
            ("ctx_proj_left", &self.spec.ctx_proj_left),
            ("ctx_proj_right", &self.spec.ctx_proj_right),
            ("ctx_neg_proj", &self.spec.ctx_neg_proj),
            ("ctx_gate_weights", &self.spec.ctx_gate_weights),
        ] {
            if !mat.is_empty() && mat.len() != self.spec.dim && mat.len() != d2 {
                bail!("{name} matrix length mismatch");
            }
        }
        if let Some(mh) = &self.spec.missing_head {
            if mh.weights.len() != NUM_MISSING_CANDIDATE_FEATURES {
                bail!("missing_head weights length mismatch");
            }
            if !mh.bias.is_finite()
                || !mh.accept_prob.is_finite()
                || !mh.min_sem_margin.is_finite()
                || mh.weights.iter().any(|w| !w.is_finite())
            {
                bail!("non-finite missing_head calibration parameter");
            }
        }
        if let Some(fh) = &self.spec.factorized_heads {
            if fh.app_weights.len() != NUM_APPLICABILITY_FEATURES
                || (!fh.app_cons_weights.is_empty()
                    && fh.app_cons_weights.len() != NUM_APPLICABILITY_FEATURES)
                || fh.corr_weights.len() != NUM_CORRECTNESS_FEATURES
            {
                bail!("factorized_heads weights length mismatch");
            }
            let scalars = [
                fh.app_bias,
                fh.app_cons_bias,
                fh.app_platt_a,
                fh.app_platt_b,
                fh.app_threshold,
                fh.corr_bias,
                fh.corr_platt_a,
                fh.corr_platt_b,
                fh.corr_threshold,
                fh.joint_threshold,
                fh.min_sem_margin,
                fh.cal_app_ece,
                fh.cal_app_brier,
                fh.cal_corr_ece,
                fh.cal_corr_brier,
                fh.cal_joint_ece,
                fh.cal_joint_brier,
                fh.cal_joint_nll,
            ];
            if scalars.iter().any(|v| !v.is_finite())
                || fh.app_weights.iter().any(|w| !w.is_finite())
                || fh.app_cons_weights.iter().any(|w| !w.is_finite())
                || fh.corr_weights.iter().any(|w| !w.is_finite())
            {
                bail!("non-finite factorized_heads parameter");
            }
        }
        if let Some(rk) = &self.spec.reranker {
            if rk.weights.len() != NUM_RERANKER_FEATURES {
                bail!("reranker weights length mismatch");
            }
            if !rk.bias.is_finite()
                || !rk.blend_weight.is_finite()
                || rk.weights.iter().any(|w| !w.is_finite())
            {
                bail!("non-finite reranker parameter");
            }
        }
        if let Some(rt) = &self.spec.router {
            if rt.weights.len() != NUM_ROUTER_FEATURES {
                bail!("router weights length mismatch");
            }
            let scalars = [
                rt.bias,
                rt.lex_dominance_threshold,
                rt.lex_fusion_weight,
                rt.sem_fusion_weight,
                rt.agree_bonus,
                rt.override_min_r0_align,
                rt.override_min_r0_margin,
                rt.override_max_conflict,
            ];
            if scalars.iter().any(|v| !v.is_finite()) || rt.weights.iter().any(|w| !w.is_finite()) {
                bail!("non-finite router parameter");
            }
        }
        if let Some(v93) = &self.spec.v93 {
            v93.validate(self.spec.dim)?;
        }
        if let Some(v94) = &self.spec.v94 {
            v94.validate()?;
        }
        if let Some(v95) = &self.spec.v95 {
            v95.validate(self.spec.dim, self.spec.subword_buckets)?;
        }
        if !self.spec.logit_temp.is_finite() || self.spec.logit_temp <= 0.0 {
            bail!("invalid semantic temperature");
        }
        let c = &self.spec.calibration;
        if [
            c.accept_prob,
            c.min_margin,
            c.min_raw_support,
            c.platt_a,
            c.platt_b,
            c.w_margin,
            c.w_zscore,
            c.w_support,
            c.cal_ece,
            c.cal_brier,
            c.target_oos_far,
            self.spec.provenance.train_ms,
        ]
        .iter()
        .any(|v| !v.is_finite())
            || !self.spec.head_bias.is_finite()
        {
            bail!("non-finite semantic calibration, provenance or head bias");
        }
        if let Some(fusion) = &self.spec.fusion {
            if [
                fusion.lex_rank_weight,
                fusion.concept_rank_weight,
                fusion.agreement_bonus,
                fusion.strong_r0_rescue_align,
                fusion.strong_r0_rescue_margin,
                fusion.strong_r0_max_conflict,
            ]
            .iter()
            .any(|v| !v.is_finite())
            {
                bail!("non-finite semantic fusion parameter");
            }
        }
        for v in self
            .spec
            .vocab_idf
            .iter()
            .chain(self.spec.vocab_scales.iter())
            .chain(self.spec.subword_scales.iter())
            .chain(self.spec.mean_center.iter())
            .chain(self.spec.proj_q.iter())
            .chain(self.spec.proj_q_bias.iter())
            .chain(self.spec.proj_c.iter())
            .chain(self.spec.proj_c_bias.iter())
            .chain(self.spec.hadamard_weights.iter())
            .chain(self.spec.head_weights.iter())
            .chain(self.spec.extra_head_weights.iter())
            .chain(self.spec.ctx_proj_left.iter())
            .chain(self.spec.ctx_proj_right.iter())
            .chain(self.spec.ctx_neg_proj.iter())
            .chain(self.spec.ctx_gate_weights.iter())
        {
            if !v.is_finite() {
                bail!("non-finite parameter in semantic representation");
            }
        }
        Ok(())
    }

    pub fn weight_ram_bytes(&self) -> usize {
        let fh_bytes = self
            .spec
            .factorized_heads
            .as_ref()
            .map(|fh| {
                (fh.app_weights.len() + fh.app_cons_weights.len() + fh.corr_weights.len() + 11)
                    * std::mem::size_of::<f64>()
            })
            .unwrap_or(0);
        let rk_bytes = self
            .spec
            .reranker
            .as_ref()
            .map(|rk| (rk.weights.len() + 2) * std::mem::size_of::<f64>())
            .unwrap_or(0);
        let rt_bytes = self
            .spec
            .router
            .as_ref()
            .map(|rt| (rt.weights.len() + 8) * std::mem::size_of::<f64>())
            .unwrap_or(0);
        let mh_bytes = self
            .spec
            .missing_head
            .as_ref()
            .map(|mh| (mh.weights.len() + 3) * std::mem::size_of::<f64>())
            .unwrap_or(0);
        let v93_bytes = self
            .spec
            .v93
            .as_ref()
            .map(|v| v.weight_ram_bytes())
            .unwrap_or(0);
        let v94_bytes = self
            .spec
            .v94
            .as_ref()
            .map(|v| v.weight_ram_bytes())
            .unwrap_or(0);
        let v95_bytes = self
            .spec
            .v95
            .as_ref()
            .map(|v| v.weight_bytes())
            .unwrap_or(0);
        self.vocab_q.len()
            + self.subword_q.len()
            + (self.spec.proj_q.len()
                + self.spec.proj_c.len()
                + self.spec.proj_q_bias.len()
                + self.spec.proj_c_bias.len()
                + self.spec.ctx_proj_left.len()
                + self.spec.ctx_proj_right.len()
                + self.spec.ctx_neg_proj.len()
                + self.spec.ctx_gate_weights.len()
                + self.spec.hadamard_weights.len()
                + self.spec.head_weights.len()
                + self.spec.extra_head_weights.len()
                + self.spec.vocab_idf.len()
                + self.spec.vocab_scales.len()
                + self.spec.subword_scales.len())
                * std::mem::size_of::<f32>()
            + fh_bytes
            + rk_bytes
            + rt_bytes
            + mh_bytes
            + v93_bytes
            + v94_bytes
            + v95_bytes
    }

    fn has_factual_specialist(&self) -> bool {
        self.spec
            .v95
            .as_ref()
            .and_then(|v| v.v96.as_ref())
            .is_some_and(|v| v.factual_relation.is_some())
    }

    fn has_choice_projection(&self) -> bool {
        self.spec
            .v95
            .as_ref()
            .and_then(|v| v.v96.as_ref())
            .is_some_and(|v| v.choice_projection.is_some())
    }

    fn container_version(&self) -> u16 {
        if self.has_choice_applicability() {
            SEMANTIC_REPR_CHOICE_APPLICABILITY_VERSION
        } else if self.has_choice_projection() {
            SEMANTIC_REPR_CHOICE_PROJECTION_VERSION
        } else if self.has_factual_specialist() {
            SEMANTIC_REPR_SPECIALIST_VERSION
        } else {
            SEMANTIC_REPR_VERSION
        }
    }

    fn has_choice_applicability(&self) -> bool {
        self.spec
            .v95
            .as_ref()
            .and_then(|v| v.v96.as_ref())
            .is_some_and(|v| v.choice_applicability.is_some())
    }

    /// Encode section body embedded into `ALRKA1` (u32 meta_len + json + vocab_q + subword_q).
    /// The high length bit marks specialist-bearing sections and makes old
    /// readers reject these as out-of-bounds instead of dropping the extension.
    pub fn to_section_bytes(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let meta = serde_json::to_vec(&self.spec)?;
        let total = 4 + meta.len() + self.vocab_q.len() + self.subword_q.len();
        if total > MAX_SEMANTIC_BYTES {
            bail!("semantic section exceeds {MAX_SEMANTIC_BYTES} bytes");
        }
        let mut out = Vec::with_capacity(total);
        let flag = (if self.has_factual_specialist() {
            SEMANTIC_SECTION_SPECIALIST_FLAG
        } else {
            0
        }) | if self.has_choice_projection() {
            SEMANTIC_SECTION_CHOICE_PROJECTION_FLAG
        } else {
            0
        } | if self.has_choice_applicability() {
            SEMANTIC_SECTION_CHOICE_APPLICABILITY_FLAG
        } else {
            0
        };
        out.extend_from_slice(&((meta.len() as u32) | flag).to_le_bytes());
        out.extend_from_slice(&meta);
        out.extend(self.vocab_q.iter().map(|b| *b as u8));
        out.extend(self.subword_q.iter().map(|b| *b as u8));
        Ok(out)
    }

    pub fn from_section_bytes(body: &[u8]) -> Result<Self> {
        if body.len() > MAX_SEMANTIC_BYTES {
            bail!("semantic section exceeds {MAX_SEMANTIC_BYTES} bytes");
        }
        if body.len() < 4 {
            bail!("semantic section truncated");
        }
        let raw_len = u32::from_le_bytes([body[0], body[1], body[2], body[3]]);
        let specialist_flag = raw_len & SEMANTIC_SECTION_SPECIALIST_FLAG != 0;
        let choice_flag = raw_len & SEMANTIC_SECTION_CHOICE_PROJECTION_FLAG != 0;
        let app_flag = raw_len & SEMANTIC_SECTION_CHOICE_APPLICABILITY_FLAG != 0;
        let meta_len = (raw_len
            & !(SEMANTIC_SECTION_SPECIALIST_FLAG
                | SEMANTIC_SECTION_CHOICE_PROJECTION_FLAG
                | SEMANTIC_SECTION_CHOICE_APPLICABILITY_FLAG)) as usize;
        if meta_len == 0 || meta_len > body.len().saturating_sub(4) {
            bail!("invalid metadata length in semantic section");
        }
        let spec: SemanticModelSpec =
            serde_json::from_slice(&body[4..4 + meta_len]).context("semantic spec JSON decode")?;
        if specialist_flag
            != spec
                .v95
                .as_ref()
                .and_then(|v| v.v96.as_ref())
                .is_some_and(|v| v.factual_relation.is_some())
        {
            bail!("semantic section specialist marker mismatch");
        }
        if choice_flag
            != spec
                .v95
                .as_ref()
                .and_then(|v| v.v96.as_ref())
                .is_some_and(|v| v.choice_projection.is_some())
        {
            bail!("semantic section choice projection marker mismatch");
        }
        if app_flag
            != spec
                .v95
                .as_ref()
                .and_then(|v| v.v96.as_ref())
                .is_some_and(|v| v.choice_applicability.is_some())
        {
            bail!("semantic section choice applicability marker mismatch");
        }
        if spec.dim > MAX_SEMANTIC_DIM
            || spec.vocab.len() > MAX_SEMANTIC_VOCAB
            || spec.subword_buckets > MAX_SUBWORD_BUCKETS
        {
            bail!("semantic spec exceeds structural limits before allocation");
        }
        let v_bytes = spec
            .vocab
            .len()
            .checked_mul(spec.dim)
            .ok_or_else(|| anyhow::anyhow!("vocab size overflow"))?;
        let s_bytes = spec
            .subword_buckets
            .checked_mul(spec.dim)
            .ok_or_else(|| anyhow::anyhow!("subword size overflow"))?;
        let expected_rem = v_bytes
            .checked_add(s_bytes)
            .ok_or_else(|| anyhow::anyhow!("payload overflow"))?;
        let rem = &body[4 + meta_len..];
        if rem.len() != expected_rem {
            bail!(
                "semantic weight payload length {} != expected {}",
                rem.len(),
                expected_rem
            );
        }
        let vocab_q: Vec<i8> = rem[..v_bytes].iter().map(|b| *b as i8).collect();
        let subword_q: Vec<i8> = rem[v_bytes..].iter().map(|b| *b as i8).collect();
        let mut vocab_lookup = HashMap::with_capacity(spec.vocab.len());
        for (i, w) in spec.vocab.iter().enumerate() {
            vocab_lookup.insert(w.clone(), i);
        }
        let model = Self::from_parts(spec, vocab_q, subword_q, vocab_lookup);
        model.validate()?;
        Ok(model)
    }

    /// Standalone `ALRSR1` container with trailing SHA-256 digest.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let section = self.to_section_bytes()?;
        let mut out = Vec::with_capacity(8 + 2 + 4 + section.len() + 32);
        out.extend_from_slice(SEMANTIC_REPR_MAGIC);
        let version = self.container_version();
        out.extend_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&(section.len() as u32).to_le_bytes());
        out.extend_from_slice(&section);
        let digest = sha256_bytes(&out);
        out.extend_from_slice(&digest);
        Ok(out)
    }

    pub fn from_bytes(raw: &[u8]) -> Result<Self> {
        if raw.len() < 14 + 32 || raw.len() > MAX_SEMANTIC_BYTES {
            bail!("ALRSR1 file length out of range");
        }
        if &raw[..8] != SEMANTIC_REPR_MAGIC {
            bail!("not an ALRSR1 semantic artifact");
        }
        let ver = u16::from_le_bytes([raw[8], raw[9]]);
        if !matches!(
            ver,
            SEMANTIC_REPR_VERSION
                | SEMANTIC_REPR_SPECIALIST_VERSION
                | SEMANTIC_REPR_CHOICE_PROJECTION_VERSION
                | SEMANTIC_REPR_CHOICE_APPLICABILITY_VERSION
        ) {
            bail!("unsupported ALRSR1 version {ver}");
        }
        let payload_end = raw.len() - 32;
        if sha256_bytes(&raw[..payload_end]).as_slice() != &raw[payload_end..] {
            bail!("ALRSR1 SHA-256 integrity mismatch");
        }
        let sec_len = u32::from_le_bytes([raw[10], raw[11], raw[12], raw[13]]) as usize;
        if 14 + sec_len != payload_end {
            bail!("ALRSR1 section length mismatch");
        }
        let model = Self::from_section_bytes(&raw[14..payload_end])?;
        if ver != model.container_version() {
            bail!("ALRSR1 specialist version mismatch");
        }
        Ok(model)
    }

    /// Append unseen domain tokens cleanly using teacher vectors without perturbing existing weights.
    pub fn augment_vocab_from_vectors(
        &mut self,
        extra_tokens: &[(String, Vec<f32>)],
    ) -> Result<usize> {
        let dim = self.spec.dim;
        let mut added_rows = Vec::new();
        let mut added_names = Vec::new();
        for (tok, vec_f32) in extra_tokens {
            if self.vocab_lookup.contains_key(tok) || vec_f32.len() != dim {
                continue;
            }
            let norm = vec_f32.iter().map(|v| v * v).sum::<f32>().sqrt();
            if norm <= 1e-6 {
                continue;
            }
            let new_idx = self.spec.vocab.len() + added_names.len();
            self.vocab_lookup.insert(tok.clone(), new_idx);
            added_names.push(tok.clone());
            added_rows.extend(vec_f32.iter().map(|v| v / norm));
        }
        if added_names.is_empty() {
            return Ok(0);
        }
        let count = added_names.len();
        let (extra_q, extra_scales) = quantize_rows(&added_rows, count, dim);
        self.spec.vocab.extend(added_names);
        self.spec.vocab_scales.extend(extra_scales);
        self.spec
            .vocab_idf
            .extend(std::iter::repeat_n(1.0f32, count));
        self.vocab_q.extend(extra_q);
        self.spec.provenance.vocab_size = self.spec.vocab.len();
        self.validate()?;
        Ok(count)
    }
}

/// One multi-candidate contrastive training example (query + positive + hard negative descriptions).
#[derive(Debug, Clone)]
pub struct ContrastiveGroup {
    pub query: String,
    pub candidate_descriptions: Vec<String>,
    /// `None` indicates an out-of-scope / missing-candidate / command-negated negative group!
    pub positive_index: Option<usize>,
    /// Optional soft teacher probability distribution over `candidate_descriptions`.
    pub teacher_probs: Option<Vec<f32>>,
}

/// Optional text-level dense teacher supervision (distilled from E5-small / PCA target).
#[derive(Debug, Clone)]
pub struct DenseTeacherTarget {
    pub text: String,
    pub target_vec: Vec<f32>,
}

#[derive(Debug, Clone)]
pub struct SemanticTrainConfig {
    pub flavor: RepresentationFlavor,
    pub dim: usize,
    pub subword_buckets: usize,
    pub max_vocab: usize,
    pub seed: u64,
    pub epochs: usize,
    pub learning_rate: f32,
    pub weight_decay: f32,
    pub temperature: f32,
    pub distill_weight: f32,
    pub oos_loss_weight: f32,
    pub train_embeddings: bool,
    pub train_projections: bool,
    pub trained_on: String,
    pub teacher_id: String,
    pub repr_version: u32,
    pub enable_contextual: bool,
    pub enable_fusion: bool,
    pub teacher_kl_weight: f32,
}

impl Default for SemanticTrainConfig {
    fn default() -> Self {
        Self {
            flavor: RepresentationFlavor::CalibratedHybridR4,
            dim: 64,
            subword_buckets: 4096,
            max_vocab: 16384,
            seed: 11,
            epochs: 14,
            learning_rate: 0.015,
            weight_decay: 1e-4,
            temperature: 0.14,
            distill_weight: 0.35,
            oos_loss_weight: 0.5,
            train_embeddings: true,
            train_projections: true,
            trained_on: "train".to_string(),
            teacher_id: "none".to_string(),
            repr_version: REPR_VERSION_V9_0,
            enable_contextual: false,
            enable_fusion: false,
            teacher_kl_weight: 0.35,
        }
    }
}

pub(crate) struct Rng64(pub(crate) u64);

impl Rng64 {
    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(crate) fn next_f32_signed(&mut self) -> f32 {
        let u = (self.next_u64() >> 40) as f32 / ((1u32 << 24) as f32);
        (u * 2.0) - 1.0
    }
}

pub(crate) fn quantize_rows(floats: &[f32], rows: usize, dim: usize) -> (Vec<i8>, Vec<f32>) {
    if dim == 0 || rows == 0 {
        return (Vec::new(), vec![0.0; rows]);
    }
    let mut scales = Vec::with_capacity(rows);
    let mut quant = Vec::with_capacity(rows * dim);
    for r in 0..rows {
        let slice = &floats[r * dim..(r + 1) * dim];
        let max_abs = slice.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let scale = if max_abs > 1e-9 { max_abs / 127.0 } else { 0.0 };
        scales.push(scale);
        if scale > 0.0 {
            for v in slice {
                quant.push((*v / scale).round().clamp(-127.0, 127.0) as i8);
            }
        } else {
            quant.extend(std::iter::repeat_n(0i8, dim));
        }
    }
    (quant, scales)
}

/// Train and quantize a compact semantic representation in pure Rust.
pub fn train_semantic_model(
    groups: &[ContrastiveGroup],
    initial_vocab_embeddings: Option<&[(String, Vec<f32>)]>,
    dense_targets: &[DenseTeacherTarget],
    config: &SemanticTrainConfig,
) -> Result<SemanticCompilerModel> {
    if config.repr_version >= REPR_VERSION_V9_1 {
        return crate::semantic_v91::train_semantic_model_v91(
            groups,
            initial_vocab_embeddings,
            dense_targets,
            config,
        );
    }
    if groups.is_empty() {
        bail!("training needs at least one contrastive group");
    }
    let started = std::time::Instant::now();
    let dim = if config.flavor == RepresentationFlavor::SparseRoleR1 {
        0
    } else {
        config.dim.clamp(8, MAX_SEMANTIC_DIM)
    };
    let sub_buckets = if dim == 0 {
        0
    } else {
        config.subword_buckets.clamp(64, MAX_SUBWORD_BUCKETS)
    };

    // Build vocabulary & IDF from training groups (+ optional pre-aligned teacher lexicon).
    let mut doc_freq: HashMap<String, usize> = HashMap::new();
    let mut n_docs = 0usize;
    let mut count_doc = |ext: &ExtractedText| {
        n_docs += 1;
        let uniq: BTreeSet<String> = ext
            .raw_units
            .iter()
            .flat_map(|u| [u.token.clone(), u.stem.clone()])
            .collect();
        for w in uniq {
            *doc_freq.entry(w).or_default() += 1;
        }
    };
    for g in groups {
        count_doc(&extract_text_features(&g.query));
        for d in &g.candidate_descriptions {
            count_doc(&extract_text_features(d));
        }
    }

    let mut vocab_map: BTreeMap<String, f32> = BTreeMap::new();
    if let Some(init) = initial_vocab_embeddings {
        for (tok, _) in init {
            if !tok.is_empty() && vocab_map.len() < config.max_vocab {
                let df = *doc_freq.get(tok).unwrap_or(&2) as f32;
                let idf = ((n_docs.max(2) as f32 / df).ln().max(0.1) + 0.5).min(4.0);
                vocab_map.insert(tok.clone(), idf);
            }
        }
    }
    let mut freq_sorted: Vec<(String, usize)> = doc_freq.into_iter().collect();
    freq_sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (tok, df) in freq_sorted {
        if vocab_map.len() >= config.max_vocab {
            break;
        }
        let idf = ((n_docs.max(2) as f32 / (df as f32)).ln().max(0.1) + 0.5).min(4.0);
        vocab_map.entry(tok).or_insert(idf);
    }

    let vocab: Vec<String> = vocab_map.keys().cloned().collect();
    let vocab_idf: Vec<f32> = vocab_map.values().copied().collect();
    let vocab_lookup: HashMap<String, usize> = vocab
        .iter()
        .enumerate()
        .map(|(i, t)| (t.clone(), i))
        .collect();

    let mut rng = Rng64(config.seed ^ 0xA076_1D64_78BD_642F);
    let mut vocab_f32 = vec![0.0f32; vocab.len() * dim];
    let mut subword_f32 = vec![0.0f32; sub_buckets * dim];
    if dim > 0 {
        let init_scale = (1.0 / (dim as f32)).sqrt() * 0.5;
        for v in vocab_f32.iter_mut() {
            *v = rng.next_f32_signed() * init_scale;
        }
        for v in subword_f32.iter_mut() {
            *v = rng.next_f32_signed() * init_scale * 0.5;
        }
        if let Some(init) = initial_vocab_embeddings {
            for (tok, vec) in init {
                if let Some(&vid) = vocab_lookup.get(tok) {
                    if vec.len() == dim {
                        vocab_f32[vid * dim..(vid + 1) * dim].copy_from_slice(vec);
                        l2_normalize_slice(&mut vocab_f32[vid * dim..(vid + 1) * dim]);
                        // Seed subword buckets gently with teacher lexical directions too.
                        let bs = extract_token_subword_buckets(tok, sub_buckets);
                        for b in bs {
                            let off = b * dim;
                            for d in 0..dim {
                                subword_f32[off + d] += vec[d] * 0.08;
                            }
                        }
                    }
                }
            }
            for b in 0..sub_buckets {
                l2_normalize_slice(&mut subword_f32[b * dim..(b + 1) * dim]);
            }
        }
    }
    let anchor_vocab_f32: Option<Vec<f32>> = if dim > 0 && initial_vocab_embeddings.is_some() {
        Some(vocab_f32.clone())
    } else {
        None
    };

    // Compute mean center over dense teacher targets (or initial embeddings) if present.
    let mut mean_center = vec![0.0f32; dim];
    if dim > 0 && !dense_targets.is_empty() {
        let mut cnt = 0usize;
        for dt in dense_targets {
            if dt.target_vec.len() == dim {
                cnt += 1;
                for (dst, &src) in mean_center.iter_mut().zip(dt.target_vec.iter()).take(dim) {
                    *dst += src;
                }
            }
        }
        if cnt > 0 {
            for v in &mut mean_center {
                *v /= cnt as f32;
            }
        }
    }

    // Initialize identity projections + interpretable structural prior on head weights.
    let mut proj_q = vec![0.0f32; dim * dim];
    let mut proj_c = vec![0.0f32; dim * dim];
    let proj_q_bias = vec![0.0f32; dim];
    let proj_c_bias = vec![0.0f32; dim];
    for d in 0..dim {
        proj_q[d * dim + d] = 1.0;
        proj_c[d * dim + d] = 1.0;
    }
    let mut hadamard_weights = vec![0.0f32; dim];
    let mut head_weights = vec![0.0f32; NUM_PAIRWISE_FEATURES];
    if dim > 0 {
        head_weights[0] = 1.5; // dense_cos
        head_weights[1] = 2.0; // asym_cos
        head_weights[2] = 2.0; // cand_maxsim_cov
        head_weights[3] = 0.8; // query_maxsim_prec
        head_weights[4] = 1.0; // maxsim_f1
        head_weights[21] = 0.6; // active_clause_asym_cos
    }
    head_weights[6] = 1.4; // sparse_tok_rec
    head_weights[7] = 0.8; // sparse_tok_prec
    head_weights[8] = 1.0; // sparse_tok_f1
    head_weights[9] = 0.6; // char4_dice
    head_weights[10] = 0.6; // bigram_jaccard
    head_weights[11] = 0.8; // concept_jaccard
    head_weights[12] = -3.5; // cmd_neg_conflict
    head_weights[13] = -1.8; // clause_neg_mismatch
    head_weights[14] = 1.2; // outcome_neg_match
    head_weights[15] = 0.8; // action_match
    head_weights[16] = -1.8; // action_conflict
    head_weights[17] = 0.8; // target_match
    head_weights[18] = -2.2; // target_conflict
    head_weights[19] = -2.0; // scope_conflict
    head_weights[20] = -2.5; // quoted_or_hypothetical
    let mut head_bias = -1.2f32;

    // Pre-extract queries, candidates, token resolutions, and invariant sparse features ONCE before epoch loop.
    #[derive(Clone)]
    struct ResolvedUnit {
        weight: f32,
        negated: bool,
        v_hit: Option<(usize, f32)>,
        pieces: Vec<(usize, f32)>,
        sids: Vec<usize>,
    }
    let resolve_units = |ext: &ExtractedText, is_query: bool| -> Vec<ResolvedUnit> {
        let units = if is_query && !ext.masked_units.is_empty() {
            &ext.masked_units
        } else {
            &ext.raw_units
        };
        units
            .iter()
            .map(|u| {
                let v_hit = vocab_lookup
                    .get(&u.token)
                    .copied()
                    .map(|id| (id, 0.85f32))
                    .or_else(|| vocab_lookup.get(&u.stem).copied().map(|id| (id, 0.70f32)));
                let pieces = if v_hit.is_none() {
                    greedy_subword_piece_ids(&u.token, &vocab_lookup)
                } else {
                    Vec::new()
                };
                ResolvedUnit {
                    weight: u.weight,
                    negated: u.negated,
                    v_hit,
                    pieces,
                    sids: extract_token_subword_buckets(&u.token, sub_buckets),
                }
            })
            .collect()
    };

    struct PreparedGroup {
        q: ExtractedText,
        q_resolved: Vec<ResolvedUnit>,
        q_act_resolved: Option<Vec<ResolvedUnit>>,
        cands: Vec<ExtractedText>,
        cands_resolved: Vec<Vec<ResolvedUnit>>,
        sparse_feats: Vec<(f64, f64, f64, f64, f64, f64)>,
        pos_idx: Option<usize>,
        teacher_probs: Option<Vec<f32>>,
    }
    let prepared: Vec<PreparedGroup> = groups
        .iter()
        .filter(|g| !g.candidate_descriptions.is_empty())
        .map(|g| {
            let q = extract_text_features(&g.query);
            let q_resolved = resolve_units(&q, true);
            let q_act_resolved = if !q.active_clause.is_empty() && q.active_clause != q.normalized {
                let qa = extract_text_features(&q.active_clause);
                Some(resolve_units(&qa, true))
            } else {
                None
            };
            let cands: Vec<ExtractedText> = g
                .candidate_descriptions
                .iter()
                .map(|d| extract_text_features(d))
                .collect();
            let mut cand_df: HashMap<&str, f32> = HashMap::new();
            for c in &cands {
                let uniq: BTreeSet<&str> = c.raw_units.iter().map(|u| u.token.as_str()).collect();
                for t in uniq {
                    *cand_df.entry(t).or_default() += 1.0;
                }
            }
            let doc_count = cands.len().max(1) as f32;
            let sparse_feats: Vec<(f64, f64, f64, f64, f64, f64)> = cands
                .iter()
                .map(|ce| encode_sparse_role_features(&q, ce, &cand_df, doc_count))
                .collect();
            let cands_resolved: Vec<Vec<ResolvedUnit>> =
                cands.iter().map(|ce| resolve_units(ce, false)).collect();
            PreparedGroup {
                q,
                q_resolved,
                q_act_resolved,
                cands,
                cands_resolved,
                sparse_feats,
                pos_idx: g.positive_index,
                teacher_probs: g.teacher_probs.clone(),
            }
        })
        .collect();

    type PreparedTargetItem = (Vec<usize>, Vec<(usize, f32)>, Vec<f32>);
    type LiveTokEntry = (Vec<f32>, f32, bool, Vec<usize>, Option<usize>);
    type LiveEncodedVecs = (Vec<f32>, Vec<f32>, Vec<LiveTokEntry>);

    let prepared_targets: Vec<PreparedTargetItem> = dense_targets
        .iter()
        .filter(|dt| dim > 0 && dt.target_vec.len() == dim)
        .map(|dt| {
            let ext = extract_text_features(&dt.text);
            let mut tids = Vec::new();
            let mut sids = Vec::new();
            for u in &ext.raw_units {
                if let Some(&id) = vocab_lookup.get(&u.token) {
                    tids.push(id);
                } else if let Some(&id) = vocab_lookup.get(&u.stem) {
                    tids.push(id);
                }
                for b in extract_token_subword_buckets(&u.token, sub_buckets) {
                    sids.push((b, u.weight));
                }
            }
            let mut tvec = dt.target_vec.clone();
            if mean_center.len() == dim {
                for d in 0..dim {
                    tvec[d] -= mean_center[d];
                }
            }
            l2_normalize_slice(&mut tvec);
            (tids, sids, tvec)
        })
        .collect();

    let mut indices: Vec<usize> = (0..prepared.len()).collect();
    let mut dt_indices: Vec<usize> = (0..prepared_targets.len()).collect();

    // Helper encoding pre-resolved units cleanly using live float tables during SGD.
    let encode_live = |units: &[ResolvedUnit],
                       vocab_f: &[f32],
                       sub_f: &[f32],
                       pq: &[f32],
                       pc: &[f32],
                       is_query: bool|
     -> LiveEncodedVecs {
        if dim == 0 {
            return (Vec::new(), Vec::new(), Vec::new());
        }
        let mut pooled = vec![0.0f32; dim];
        let mut tok_vecs = Vec::with_capacity(units.len());
        let mut sub_v = vec![0.0f32; dim];
        let mut piece_v = vec![0.0f32; dim];
        for u in units {
            let mut tv = vec![0.0f32; dim];
            sub_v.fill(0.0);
            if sub_buckets > 0 {
                for &b in &u.sids {
                    let off = b * dim;
                    for d in 0..dim {
                        sub_v[d] += sub_f[off + d];
                    }
                }
                l2_normalize_slice(&mut sub_v);
            }
            let w = if let Some((vid, alpha)) = u.v_hit {
                let off = vid * dim;
                tv.copy_from_slice(&vocab_f[off..off + dim]);
                l2_normalize_slice(&mut tv);
                for d in 0..dim {
                    tv[d] = alpha * tv[d] + (1.0 - alpha) * sub_v[d];
                }
                l2_normalize_slice(&mut tv);
                vocab_idf[vid] * u.weight
            } else if !u.pieces.is_empty() {
                piece_v.fill(0.0);
                for &(pid, pw) in &u.pieces {
                    let off = pid * dim;
                    for d in 0..dim {
                        piece_v[d] += vocab_f[off + d] * pw;
                    }
                }
                l2_normalize_slice(&mut piece_v);
                for d in 0..dim {
                    tv[d] = 0.78 * piece_v[d] + 0.22 * sub_v[d];
                }
                l2_normalize_slice(&mut tv);
                u.weight
            } else {
                tv.copy_from_slice(&sub_v);
                u.weight
            };
            let sw = if u.negated { -0.45 * w } else { w };
            for d in 0..dim {
                pooled[d] += tv[d] * sw;
            }
            tok_vecs.push((tv, w, u.negated, u.sids.clone(), u.v_hit.map(|(id, _)| id)));
        }
        l2_normalize_slice(&mut pooled);
        if mean_center.len() == dim {
            for d in 0..dim {
                pooled[d] -= mean_center[d];
            }
            l2_normalize_slice(&mut pooled);
        }
        let asym = if is_query {
            apply_linear_norm(pq, &proj_q_bias, &pooled, dim)
        } else {
            apply_linear_norm(pc, &proj_c_bias, &pooled, dim)
        };
        (pooled, asym, tok_vecs)
    };

    for epoch in 0..config.epochs {
        let lr = config.learning_rate / (1.0 + (epoch as f32) * 0.12);
        // 1. Optional dense teacher cosine distillation pass over train texts.
        if dim > 0
            && config.train_embeddings
            && config.distill_weight > 0.0
            && !dt_indices.is_empty()
        {
            for i in (1..dt_indices.len()).rev() {
                let j = (rng.next_u64() as usize) % (i + 1);
                dt_indices.swap(i, j);
            }
            let dl_rate = lr * config.distill_weight;
            for &di in &dt_indices {
                let (ref tids, ref sids, ref target_vec) = prepared_targets[di];
                if tids.is_empty() && sids.is_empty() {
                    continue;
                }
                let mut pool = vec![0.0f32; dim];
                for &vid in tids {
                    let off = vid * dim;
                    let w = vocab_idf[vid];
                    for d in 0..dim {
                        pool[d] += vocab_f32[off + d] * w;
                    }
                }
                for &(b, w) in sids {
                    let off = b * dim;
                    for d in 0..dim {
                        pool[d] += subword_f32[off + d] * w * 0.25;
                    }
                }
                l2_normalize_slice(&mut pool);
                let step = dl_rate / ((tids.len() + sids.len()).max(1) as f32).sqrt();
                for &vid in tids {
                    let off = vid * dim;
                    for d in 0..dim {
                        let g = pool[d] - target_vec[d];
                        let reg = anchor_vocab_f32
                            .as_deref()
                            .map(|a| 0.35 * (vocab_f32[off + d] - a[off + d]))
                            .unwrap_or(config.weight_decay * vocab_f32[off + d]);
                        vocab_f32[off + d] -= step * 0.45 * (g + reg);
                    }
                }
                for &(b, _) in sids {
                    let off = b * dim;
                    for d in 0..dim {
                        let g = pool[d] - target_vec[d];
                        subword_f32[off + d] -=
                            step * 0.3 * (g + config.weight_decay * subword_f32[off + d]);
                    }
                }
            }
        }

        // 2. Main Listwise InfoNCE + NLI Soft Distillation + OOS Binary Margin SGD.
        for i in (1..indices.len()).rev() {
            let j = (rng.next_u64() as usize) % (i + 1);
            indices.swap(i, j);
        }

        for &gi in &indices {
            let g = &prepared[gi];

            let (q_pool, q_asym, q_toks) = encode_live(
                &g.q_resolved,
                &vocab_f32,
                &subword_f32,
                &proj_q,
                &proj_c,
                true,
            );
            let q_act_asym = g
                .q_act_resolved
                .as_ref()
                .map(|qa| encode_live(qa, &vocab_f32, &subword_f32, &proj_q, &proj_c, true).1);

            let mut c_encodings = Vec::with_capacity(g.cands.len());
            let mut phis = Vec::with_capacity(g.cands.len());
            let mut logits = Vec::with_capacity(g.cands.len());
            let mut hads = Vec::with_capacity(g.cands.len());

            for (ci, ce) in g.cands.iter().enumerate() {
                let (c_pool, c_asym, c_toks) = encode_live(
                    &g.cands_resolved[ci],
                    &vocab_f32,
                    &subword_f32,
                    &proj_q,
                    &proj_c,
                    false,
                );

                let (sp_rec, sp_prec, sp_f1, char4_dice, bigram_j, concept_j) = g.sparse_feats[ci];

                let dense_cos = if dim > 0 {
                    dot_slice(&q_pool, &c_pool) as f64
                } else {
                    0.0
                };
                let asym_cos = if dim > 0 {
                    dot_slice(&q_asym, &c_asym) as f64
                } else {
                    0.0
                };
                let active_cos = match q_act_asym.as_ref() {
                    Some(qa) if dim > 0 => dot_slice(qa, &c_asym) as f64,
                    _ => asym_cos,
                };
                let mut had = 0.0f64;
                if dim > 0 {
                    for d in 0..dim {
                        had += (hadamard_weights[d] * q_asym[d] * c_asym[d]) as f64;
                    }
                }
                let mut c_ms = 0.0f64;
                let mut q_ms = 0.0f64;
                if dim > 0 && !q_toks.is_empty() && !c_toks.is_empty() {
                    let (mut cs, mut cw) = (0.0f64, 0.0f64);
                    for (cv, wt, cneg, _, _) in &c_toks {
                        let best = q_toks
                            .iter()
                            .map(|(qv, _, qneg, _, _)| {
                                let d = dot_slice(qv, cv);
                                if *qneg != *cneg {
                                    -0.55 * d
                                } else {
                                    d
                                }
                            })
                            .fold(-1.0f32, f32::max);
                        cs += (*wt as f64) * (best as f64);
                        cw += *wt as f64;
                    }
                    c_ms = cs / cw.max(1e-6);

                    let (mut qs, mut qw) = (0.0f64, 0.0f64);
                    for (qv, wt, qneg, _, _) in &q_toks {
                        let best = c_toks
                            .iter()
                            .map(|(cv, _, cneg, _, _)| {
                                let d = dot_slice(qv, cv);
                                if *qneg != *cneg {
                                    -0.55 * d
                                } else {
                                    d
                                }
                            })
                            .fold(-1.0f32, f32::max);
                        qs += (*wt as f64) * (best as f64);
                        qw += *wt as f64;
                    }
                    q_ms = qs / qw.max(1e-6);
                }
                let ms_f1 = if c_ms > 0.0 && q_ms > 0.0 {
                    2.0 * c_ms * q_ms / (c_ms + q_ms)
                } else {
                    c_ms.min(q_ms)
                };

                let c_is_keep = ce
                    .raw_units
                    .iter()
                    .any(|u| KEEP_MARKERS.contains(&u.token.as_str()));
                let c_is_neg_state = ce
                    .raw_units
                    .iter()
                    .any(|u| MISSING_NEGATIVE_MARKERS.contains(&u.token.as_str()));
                let cmd_neg_conflict =
                    if g.q.is_cmd_negated && !c_is_keep && !ce.has_clause_negation {
                        1.0
                    } else {
                        0.0
                    };
                let clause_neg_mismatch = if !g.q.is_outcome_neg
                    && (g.q.has_clause_negation != ce.has_clause_negation)
                    && !c_is_keep
                {
                    1.0
                } else {
                    0.0
                };
                let outcome_neg_match = if g.q.is_outcome_neg && c_is_neg_state {
                    1.0
                } else {
                    0.0
                };
                let (action_match, action_conflict) = match (g.q.action, ce.action) {
                    (Some(qa), Some(ca)) => {
                        if qa == ca {
                            (1.0, 0.0)
                        } else {
                            (0.0, 1.0)
                        }
                    }
                    _ => (0.0, 0.0),
                };
                let (target_match, target_conflict) = match (g.q.target, ce.target) {
                    (Some(qt), Some(ct)) => {
                        if qt == ct {
                            (1.0, 0.0)
                        } else {
                            (0.0, 1.0)
                        }
                    }
                    _ => (0.0, 0.0),
                };
                let scope_conflict = match (g.q.scope, ce.scope) {
                    (Some(qs), Some(cs)) if qs != cs => 1.0,
                    _ => 0.0,
                };
                let quoted_flag = if g.q.is_quoted_or_hypothetical {
                    1.0
                } else {
                    0.0
                };
                let len_ratio =
                    ((g.q.raw_units.len() as f64 + 1.0) / (ce.raw_units.len() as f64 + 1.0)).ln();

                let mut phi = [0.0f64; NUM_PAIRWISE_FEATURES];
                phi[0] = dense_cos;
                phi[1] = asym_cos;
                phi[2] = c_ms;
                phi[3] = q_ms;
                phi[4] = ms_f1;
                phi[5] = c_ms.max(sp_rec);
                phi[6] = sp_rec;
                phi[7] = sp_prec;
                phi[8] = sp_f1;
                phi[9] = char4_dice;
                phi[10] = bigram_j;
                phi[11] = concept_j;
                phi[12] = cmd_neg_conflict;
                phi[13] = clause_neg_mismatch;
                phi[14] = outcome_neg_match;
                phi[15] = action_match;
                phi[16] = action_conflict;
                phi[17] = target_match;
                phi[18] = target_conflict;
                phi[19] = scope_conflict;
                phi[20] = quoted_flag;
                phi[21] = active_cos;
                phi[22] = asym_cos.max(c_ms);
                phi[23] = len_ratio.clamp(-2.5, 2.5);

                let mut z = head_bias as f64 + had;
                for (w, x) in head_weights.iter().zip(phi.iter()) {
                    z += (*w as f64) * *x;
                }
                logits.push(z / (config.temperature as f64).max(0.05));
                phis.push(phi);
                hads.push(had);
                c_encodings.push((c_pool, c_asym, c_toks));
            }

            // Compute combined listwise softmax + teacher KL + binary OOS margin gradients.
            let n_c = logits.len();
            let mut probs = vec![0.0f64; n_c];
            let mx = logits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let exps: Vec<f64> = logits.iter().map(|z| (*z - mx).exp()).collect();
            let esum = exps.iter().sum::<f64>().max(1e-12);
            for (i, e) in exps.iter().enumerate() {
                probs[i] = *e / esum;
            }

            let mut dlogits = vec![0.0f32; n_c];
            if let Some(pos_i) = g.pos_idx {
                if pos_i < n_c {
                    for i in 0..n_c {
                        let y = if i == pos_i { 1.0 } else { 0.0 };
                        // Combine listwise softmax InfoNCE gradient + pairwise BCE gradient.
                        let bprob = sigmoid(logits[i] * (config.temperature as f64));
                        let list_grad = probs[i] - y;
                        let bin_weight = if y > 0.5 {
                            0.5
                        } else {
                            0.5 / ((n_c - 1).max(1) as f64)
                        };
                        let bin_grad = (bprob - y) * bin_weight * 0.5;
                        let teacher_grad = match &g.teacher_probs {
                            Some(tp) if tp.len() == n_c => (probs[i] - tp[i] as f64) * 0.35,
                            _ => 0.0,
                        };
                        dlogits[i] = (list_grad + bin_grad + teacher_grad) as f32;
                    }
                }
            } else {
                // OOS / missing-candidate / command-negated group: push all logits negative cleanly!
                let scale = config.oos_loss_weight / (n_c as f32).sqrt();
                for i in 0..n_c {
                    let bprob = sigmoid(logits[i] * (config.temperature as f64)) as f32;
                    dlogits[i] = bprob * scale;
                }
            }

            // Update pairwise head weights & bias.
            let mut dbias = 0.0f32;
            for i in 0..n_c {
                let dl = dlogits[i];
                if dl.abs() < 1e-8 {
                    continue;
                }
                dbias += dl;
                for (f_idx, w) in head_weights.iter_mut().enumerate() {
                    let g_w = dl * (phis[i][f_idx] as f32) + config.weight_decay * *w;
                    *w -= lr * g_w.clamp(-2.0, 2.0);
                }
            }
            head_bias -= lr * dbias.clamp(-2.0, 2.0);

            if dim == 0 {
                continue;
            }

            // Backpropagate semantic cosine & projection signals into (P_q, P_c, hadamard, vocab, subword).
            let asym_coeff = head_weights[1].max(0.1) + head_weights[0].max(0.1);
            let mut grad_q = vec![0.0f32; dim];
            let mut has_q_grad = false;

            for (i, (c_pool, c_asym, c_toks)) in c_encodings.iter().enumerate() {
                let dl = dlogits[i];
                if dl.abs() < 1e-6 {
                    continue;
                }
                has_q_grad = true;
                let coeff = (dl * asym_coeff).clamp(-3.0, 3.0);

                // Hadamard weights update
                for d in 0..dim {
                    let gh = dl * q_asym[d] * c_asym[d] + config.weight_decay * hadamard_weights[d];
                    hadamard_weights[d] -= lr * 0.25 * gh;
                }

                // Target direction push on asymmetric projections & embeddings
                for d in 0..dim {
                    grad_q[d] += coeff * c_asym[d];
                }

                if config.train_projections {
                    let proj_lr = lr * 0.20;
                    let proj_reg = if anchor_vocab_f32.is_some() {
                        0.22f32
                    } else {
                        0.04f32
                    }
                    .max(config.weight_decay);
                    for row in 0..dim {
                        let c_target_d =
                            coeff * (q_asym[row] + hadamard_weights[row] * q_asym[row]);
                        let q_target_d = coeff * c_asym[row];
                        let row_off = row * dim;
                        for col in 0..dim {
                            // Keep asymmetric projections shrunk toward identity instead of zero.
                            let diag = if row == col { 1.0f32 } else { 0.0f32 };
                            proj_c[row_off + col] -= proj_lr
                                * (c_target_d * c_pool[col]
                                    + proj_reg * (proj_c[row_off + col] - diag));
                            proj_q[row_off + col] -= proj_lr
                                * (q_target_d * q_pool[col]
                                    + proj_reg * (proj_q[row_off + col] - diag));
                        }
                    }
                }

                let (tok_scale, tok_cap, anchor_reg) = if anchor_vocab_f32.is_some() {
                    (0.08f32, 0.012f32, 0.80f32)
                } else {
                    (0.45f32, 0.05f32, 0.0f32)
                };

                if config.train_embeddings {
                    let tok_lr =
                        (lr * tok_scale / (c_toks.len().max(1) as f32).sqrt()).min(tok_cap);
                    for (cv, wt, cneg, csids, cvid) in c_toks {
                        let sgn = if *cneg { -0.4 } else { 1.0 };
                        let s_coeff = coeff * *wt * sgn;
                        // MaxSim token-level match pull/push with best-matching query token.
                        let best_q_vec = q_toks
                            .iter()
                            .max_by(|a, b| dot_slice(&a.0, cv).total_cmp(&dot_slice(&b.0, cv)))
                            .map(|(qv, _, _, _, _)| qv.as_slice());
                        if let Some(vid) = cvid {
                            let off = vid * dim;
                            for d in 0..dim {
                                let ms_g = best_q_vec.map(|qv| qv[d] * 0.35).unwrap_or(0.0);
                                let reg = anchor_vocab_f32
                                    .as_deref()
                                    .map(|a| anchor_reg * (vocab_f32[off + d] - a[off + d]))
                                    .unwrap_or(config.weight_decay * vocab_f32[off + d]);
                                vocab_f32[off + d] -= tok_lr * (s_coeff * (q_asym[d] + ms_g) + reg);
                            }
                        }
                        for &b in csids {
                            let off = b * dim;
                            for d in 0..dim {
                                let ms_g = best_q_vec.map(|qv| qv[d] * 0.35).unwrap_or(0.0);
                                subword_f32[off + d] -= tok_lr
                                    * 0.35
                                    * (s_coeff * (q_asym[d] + ms_g)
                                        + config.weight_decay * subword_f32[off + d]);
                            }
                        }
                    }
                }
            }

            if has_q_grad && config.train_embeddings && !q_toks.is_empty() {
                let (tok_scale, tok_cap, anchor_reg) = if anchor_vocab_f32.is_some() {
                    (0.08f32, 0.012f32, 0.80f32)
                } else {
                    (0.45f32, 0.05f32, 0.0f32)
                };
                let tok_lr = (lr * tok_scale / (q_toks.len().max(1) as f32).sqrt()).min(tok_cap);
                for (_, wt, qneg, qsids, qvid) in &q_toks {
                    let sgn = if *qneg { -0.4 } else { 1.0 };
                    let s_coeff = *wt * sgn;
                    if let Some(vid) = qvid {
                        let off = vid * dim;
                        for d in 0..dim {
                            let reg = anchor_vocab_f32
                                .as_deref()
                                .map(|a| anchor_reg * (vocab_f32[off + d] - a[off + d]))
                                .unwrap_or(config.weight_decay * vocab_f32[off + d]);
                            vocab_f32[off + d] -= tok_lr * (s_coeff * grad_q[d] + reg);
                        }
                    }
                    for &b in qsids {
                        let off = b * dim;
                        for d in 0..dim {
                            subword_f32[off + d] -= tok_lr
                                * 0.35
                                * (s_coeff * grad_q[d]
                                    + config.weight_decay * subword_f32[off + d]);
                        }
                    }
                }
            }
        }
    }

    let (vocab_q, vocab_scales) = quantize_rows(&vocab_f32, vocab.len(), dim);
    let (subword_q, subword_scales) = quantize_rows(&subword_f32, sub_buckets, dim);

    let spec = SemanticModelSpec {
        flavor: config.flavor,
        dim,
        vocab: vocab.clone(),
        vocab_idf,
        vocab_scales,
        subword_buckets: sub_buckets,
        subword_scales,
        mean_center,
        proj_q,
        proj_q_bias,
        proj_c,
        proj_c_bias,
        hadamard_weights,
        head_weights,
        head_bias,
        logit_temp: config.temperature.max(0.05),
        calibration: SemanticCalibration::default(),
        provenance: SemanticProvenance {
            trained_on: config.trained_on.clone(),
            teacher_id: config.teacher_id.clone(),
            seed: config.seed,
            epochs: config.epochs,
            train_pairs: groups.len(),
            vocab_size: vocab.len(),
            subword_buckets: sub_buckets,
            dim,
            train_ms: started.elapsed().as_secs_f64() * 1e3,
        },
        repr_version: REPR_VERSION_V9_0,
        ctx_proj_left: Vec::new(),
        ctx_proj_right: Vec::new(),
        ctx_neg_proj: Vec::new(),
        extra_head_weights: Vec::new(),
        fusion: None,
        missing_head: None,
        ctx_gate_weights: Vec::new(),
        factorized_heads: None,
        reranker: None,
        router: None,
        v93: None,
        v94: None,
        v95: None,
    };
    let model = SemanticCompilerModel::from_parts(spec, vocab_q, subword_q, vocab_lookup);
    model.validate()?;
    Ok(model)
}

/// Query, `(label, description)` candidates, and gold label for calibration.
pub type CalIdExample = (String, Vec<(String, String)>, String);
/// Query and `(label, description)` candidates for out-of-scope calibration.
pub type CalOosExample = (String, Vec<(String, String)>);

/// Fit Top-1 open-world Platt calibration and acceptance thresholds strictly on a held-out calibration split.
pub fn calibrate_semantic_model(
    model: &mut SemanticCompilerModel,
    cal_id_examples: &[CalIdExample],
    cal_oos_examples: &[CalOosExample],
    target_oos_far: f64,
    cal_digest: &str,
) {
    let cal_cfg = SemanticCalibration {
        w_margin: default_w_margin(),
        w_zscore: default_w_zscore(),
        w_support: default_w_support(),
        ..model.spec.calibration.clone()
    };
    let mut top1_pairs: Vec<(f64, bool)> = Vec::new();
    let mut id_top_ow = Vec::new();
    let mut oos_all_ow = Vec::new();
    let mut non_struct_oos_ow = Vec::new();
    let mut dropped_top_ow = Vec::new();

    for (idx, (q, cands, gold)) in cal_id_examples.iter().enumerate() {
        let out = model.decide(q, cands);
        if !out.ranking.is_empty() {
            let (ow_raw, _) = compute_open_world_raw(&out.ranking, &cal_cfg);
            let best_is_gold = out.ranking[0].label == *gold;
            top1_pairs.push((ow_raw, best_is_gold));
            if best_is_gold {
                id_top_ow.push(ow_raw);
            }
        }
        if idx % 3 == 0 && cands.len() >= 4 {
            let dropped: Vec<(String, String)> = cands
                .iter()
                .filter(|(lbl, _)| lbl != gold)
                .cloned()
                .collect();
            if !dropped.is_empty() {
                let d_out = model.decide(q, &dropped);
                if !d_out.ranking.is_empty() {
                    let (d_ow, _) = compute_open_world_raw(&d_out.ranking, &cal_cfg);
                    top1_pairs.push((d_ow, false));
                    dropped_top_ow.push(d_ow);
                }
            }
        }
    }
    for (q, cands) in cal_oos_examples {
        let out = model.decide(q, cands);
        if !out.ranking.is_empty() {
            let (ow_raw, _) = compute_open_world_raw(&out.ranking, &cal_cfg);
            top1_pairs.push((ow_raw, false));
            oos_all_ow.push(ow_raw);
            let is_structural = out.reason == "quoted_or_hypothetical_abstain"
                || out.reason == "negated_command_conflict";
            if !is_structural {
                non_struct_oos_ow.push(ow_raw);
            }
        }
    }

    // Fit 1D Platt scaling (a, b) via centered 2D damped Newton-Raphson (invariant to logit scale/shift).
    let (mut a, mut b) = (0.2f64, 0.0f64);
    if !top1_pairs.is_empty() {
        let total_f = top1_pairs.len() as f64;
        let z_mean = top1_pairs.iter().map(|(z, _)| *z).sum::<f64>() / total_f;
        let (mut a_s, mut b_s) = (0.2f64, 0.0f64);
        let ridge = 1e-3;
        for _step in 0..32 {
            let (mut ga, mut gb) = (ridge * a_s, ridge * b_s);
            let (mut h_aa, mut h_ab, mut h_bb) = (ridge, 0.0, ridge);
            for &(z, y) in &top1_pairs {
                let zc = z - z_mean;
                let p = sigmoid(a_s * zc + b_s);
                let err = p - if y { 1.0 } else { 0.0 };
                let w = (p * (1.0 - p)).max(1e-6);
                ga += (err * zc) / total_f;
                gb += err / total_f;
                h_aa += (w * zc * zc) / total_f;
                h_ab += (w * zc) / total_f;
                h_bb += w / total_f;
            }
            let det = h_aa * h_bb - h_ab * h_ab;
            if det.abs() < 1e-12 {
                break;
            }
            let da = (h_bb * ga - h_ab * gb) / det;
            let db = (h_aa * gb - h_ab * ga) / det;
            a_s = (a_s - 0.75 * da).clamp(0.02, 4.0);
            b_s = (b_s - 0.75 * db).clamp(-8.0, 8.0);
            if da.abs() < 1e-7 && db.abs() < 1e-7 {
                break;
            }
        }
        a = a_s;
        b = (b_s - a_s * z_mean).clamp(-20.0, 10.0);
    }

    // Select acceptance probability at requested OOS False Acceptance Rate on non-structural OOS examples.
    let thr_source = if !non_struct_oos_ow.is_empty() {
        &non_struct_oos_ow
    } else if !oos_all_ow.is_empty() {
        &oos_all_ow
    } else {
        &dropped_top_ow
    };
    let mut oos_probs: Vec<f64> = thr_source.iter().map(|z| sigmoid(a * *z + b)).collect();
    oos_probs.sort_by(|x, y| x.total_cmp(y));
    let accept_prob = if !oos_probs.is_empty() {
        let pos = ((oos_probs.len() - 1) as f64) * (1.0 - target_oos_far.clamp(0.01, 0.25));
        let lo = (pos.floor() as usize).min(oos_probs.len() - 1);
        let hi = (pos.ceil() as usize).min(oos_probs.len() - 1);
        let frac = pos - (lo as f64);
        let q = oos_probs[lo] * (1.0 - frac) + oos_probs[hi] * frac;
        q.clamp(0.25, 0.80)
    } else {
        let mut id_p: Vec<f64> = id_top_ow.iter().map(|z| sigmoid(a * *z + b)).collect();
        id_p.sort_by(|x, y| x.total_cmp(y));
        if id_p.is_empty() {
            0.45
        } else {
            id_p[id_p.len() / 10].clamp(0.25, 0.70)
        }
    };

    // Measure Top-1 open-world calibration Brier and ECE across held-out calibration trials.
    let mut brier = 0.0;
    let mut bins = [(0usize, 0.0f64, 0.0f64); 10];
    for &(z, y) in &top1_pairs {
        let p = sigmoid(a * z + b);
        let t = if y { 1.0 } else { 0.0 };
        brier += (p - t) * (p - t);
        let bi = ((p * 10.0).floor() as usize).min(9);
        bins[bi].0 += 1;
        bins[bi].1 += p;
        bins[bi].2 += t;
    }
    let total_p = top1_pairs.len().max(1) as f64;
    let ece: f64 = bins
        .iter()
        .filter(|(c, _, _)| *c > 0)
        .map(|(c, ps, ys)| ((*ps / *c as f64) - (*ys / *c as f64)).abs() * (*c as f64 / total_p))
        .sum();

    model.spec.calibration = SemanticCalibration {
        accept_prob,
        min_margin: 0.008,
        min_raw_support: 0.06,
        platt_a: a,
        platt_b: b,
        w_margin: cal_cfg.w_margin,
        w_zscore: cal_cfg.w_zscore,
        w_support: cal_cfg.w_support,
        cal_ece: ece,
        cal_brier: brier / total_p,
        target_oos_far,
        calibration_digest: cal_digest.to_string(),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_model_trains_quantizes_roundtrips_and_is_invariant() {
        let groups = vec![
            ContrastiveGroup {
                query: "two charges appeared on my statement for one purchase".into(),
                candidate_descriptions: vec![
                    "A payment processed more than once for one purchase".into(),
                    "Customer cannot sign into the portal".into(),
                    "Expected reimbursement has not arrived".into(),
                ],
                positive_index: Some(0),
                teacher_probs: None,
            },
            ContrastiveGroup {
                query: "cannot log into my mobile account after password reset".into(),
                candidate_descriptions: vec![
                    "A payment processed more than once for one purchase".into(),
                    "Customer cannot sign into the portal".into(),
                    "Expected reimbursement has not arrived".into(),
                ],
                positive_index: Some(1),
                teacher_probs: None,
            },
            ContrastiveGroup {
                query: "do not cancel my outgoing wire transfer".into(),
                candidate_descriptions: vec![
                    "Customer instructs halting an outgoing bank transfer".into(),
                    "Customer wants to preserve service untouched".into(),
                ],
                positive_index: Some(1),
                teacher_probs: None,
            },
        ];
        let mut model = train_semantic_model(
            &groups,
            None,
            &[],
            &SemanticTrainConfig {
                dim: 32,
                epochs: 8,
                subword_buckets: 256,
                ..SemanticTrainConfig::default()
            },
        )
        .expect("train semantic model");
        model.spec.calibration.accept_prob = 0.25;
        model.spec.calibration.min_raw_support = -1.0;

        let bytes = model.to_bytes().expect("encode ALRSR1");
        let loaded = SemanticCompilerModel::from_bytes(&bytes).expect("decode ALRSR1");

        let cands: Vec<(String, String)> = vec![
            (
                "dup".into(),
                "A payment processed more than once for one purchase".into(),
            ),
            (
                "login".into(),
                "Customer cannot sign into the portal".into(),
            ),
            (
                "ref".into(),
                "Expected reimbursement has not arrived".into(),
            ),
        ];
        let mut rev = cands.clone();
        rev.reverse();
        let renamed = vec![
            ("id0".into(), cands[0].1.clone()),
            ("id1".into(), cands[1].1.clone()),
            ("id2".into(), cands[2].1.clone()),
        ];

        let q = "twin debits showed up after a single checkout";
        let o1 = loaded.decide(q, &cands);
        let o2 = loaded.decide(q, &rev);
        let o3 = loaded.decide(q, &renamed);
        assert_eq!(
            o1.ranking.iter().map(|c| &c.label).collect::<Vec<_>>(),
            o2.ranking.iter().map(|c| &c.label).collect::<Vec<_>>()
        );
        for (a, b) in o1.ranking.iter().zip(o3.ranking.iter()) {
            assert!((a.raw_logit - b.raw_logit).abs() < 1e-12);
        }
    }

    #[test]
    fn corrupt_alrsr1_is_rejected_without_panicking() {
        let mut raw = vec![0u8; 64];
        raw[..8].copy_from_slice(SEMANTIC_REPR_MAGIC);
        assert!(SemanticCompilerModel::from_bytes(&raw).is_err());
    }
}
