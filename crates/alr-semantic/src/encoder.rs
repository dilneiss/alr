//! CPU ONNX sentence encoder.
//!
//! Contract (from the model card, see `models/semantic/e5-small/manifest.json`):
//! * inputs are prefixed with `query: ` for questions and `passage: ` for
//!   documents;
//! * the sentence vector is the mean of token states over `attention_mask == 1`;
//! * the vector is L2-normalized afterwards.
//!
//! Any of those three being wrong still produces plausible-looking numbers,
//! which is why they are declared in the manifest and checked against a
//! reference implementation instead of being left to a default.
//!
//! V8.4 changes, all measured in `data/audit/v8/v8.4-semantic-profile.json`:
//! * a bounded pool of ONNX sessions instead of one mutex-serialized session, so
//!   concurrent requests are not forced to queue behind a single inference;
//! * explicit token truncation with a counter, so a shortened input is visible
//!   instead of silently losing attention positions;
//! * stage timings (tokenize / tensor / inference / pool) for the profile.

use crate::error::SemanticError;
#[cfg(feature = "onnx")]
use crate::manifest::{EncoderSpec, Pooling};
#[cfg(feature = "onnx")]
use crate::store::ModelStore;
#[cfg(feature = "onnx")]
use parking_lot::Mutex;
#[cfg(feature = "onnx")]
use std::path::Path;
#[cfg(feature = "onnx")]
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
#[cfg(feature = "onnx")]
use tokenizers::Tokenizer;

/// Semantic encoder abstraction. `encode` is the per-text form from the
/// mission; `encode_batch` exists because per-token cost dominates and batching
/// is the difference between usable and unusable on CPU.
pub trait SemanticEncoder: Send + Sync {
    fn model_id(&self) -> &str;
    fn dimension(&self) -> usize;
    fn encode(&self, text: &str) -> Result<Vec<f32>, SemanticError>;
    fn encode_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, SemanticError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodeMode {
    Query,
    Passage,
}

/// Bounded encoder construction options. Defaults are deliberately small: the
/// headless-semantic profile must not consume every core just to embed one
/// sentence.
#[cfg(feature = "onnx")]
#[derive(Debug, Clone, Copy)]
pub struct EncoderOptions {
    pub threads: usize,
    pub sessions: usize,
    pub max_tokens: usize,
}

#[cfg(feature = "onnx")]
impl Default for EncoderOptions {
    fn default() -> Self {
        Self {
            threads: 2,
            sessions: 2,
            max_tokens: 512,
        }
    }
}

#[cfg(feature = "onnx")]
impl EncoderOptions {
    pub fn new(threads: usize, sessions: usize, max_tokens: usize) -> Self {
        Self {
            threads: threads.clamp(1, 16),
            sessions: sessions.clamp(1, 16),
            max_tokens: max_tokens.clamp(8, 512),
        }
    }
}

/// Stage timings for one encode call. Microseconds.
#[cfg(feature = "onnx")]
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct EncodeStages {
    pub tokenize_us: f64,
    pub tensor_us: f64,
    pub inference_us: f64,
    pub pooling_us: f64,
    pub total_us: f64,
    pub tokens: usize,
    pub truncated_tokens: usize,
}

#[cfg(feature = "onnx")]
pub struct E5OnnxEncoder {
    model_id: String,
    dimension: usize,
    spec: EncoderSpec,
    tokenizer: Tokenizer,
    sessions: Vec<Mutex<ort::session::Session>>,
    next_session: AtomicUsize,
    input_names: Vec<String>,
    threads: usize,
    max_tokens: usize,
    truncated_inputs: AtomicU64,
}

#[cfg(feature = "onnx")]
impl E5OnnxEncoder {
    /// Load from a verified model store entry. Refuses unverified bytes.
    pub fn load(store: &ModelStore, slug: &str, threads: usize) -> Result<Self, SemanticError> {
        Self::load_with_options(store, slug, EncoderOptions::new(threads, 2, 512))
    }

    /// Load with an explicit pool size and truncation limit.
    pub fn load_with_options(
        store: &ModelStore,
        slug: &str,
        options: EncoderOptions,
    ) -> Result<Self, SemanticError> {
        let manifest = store.require_verified(slug)?;
        let spec = manifest
            .encoder
            .clone()
            .ok_or_else(|| SemanticError::Manifest {
                slug: slug.to_string(),
                detail: "not an embedding model".into(),
            })?;
        let model_path = store.file_path(slug, "model.onnx");
        let tokenizer_path = store.file_path(slug, "tokenizer.json");
        let tokenizer = Tokenizer::from_file(&tokenizer_path).map_err(|e| {
            SemanticError::Tokenization(format!("{}: {e}", tokenizer_path.display()))
        })?;
        // Loading is serialized on purpose: the first session build allocates the
        // ORT arena and must not race other builders in the same process.
        let mut sessions = Vec::with_capacity(options.sessions);
        for _ in 0..options.sessions {
            sessions.push(Mutex::new(build_session(&model_path, options.threads)?));
        }
        let input_names = sessions[0]
            .lock()
            .inputs
            .iter()
            .map(|i| i.name.to_string())
            .collect::<Vec<_>>();
        Ok(Self {
            model_id: format!("{}@{}", manifest.repo, &manifest.revision[..12]),
            dimension: spec.dimension,
            spec,
            tokenizer,
            sessions,
            next_session: AtomicUsize::new(0),
            input_names,
            threads: options.threads,
            max_tokens: options.max_tokens.clamp(8, 512),
            truncated_inputs: AtomicU64::new(0),
        })
    }

    pub fn threads(&self) -> usize {
        self.threads
    }

    pub fn sessions(&self) -> usize {
        self.sessions.len()
    }

    pub fn max_tokens(&self) -> usize {
        self.max_tokens
    }

    pub fn truncated_inputs(&self) -> u64 {
        self.truncated_inputs.load(Ordering::Relaxed)
    }

    pub fn spec(&self) -> &EncoderSpec {
        &self.spec
    }

    pub fn encode_query(&self, text: &str) -> Result<Vec<f32>, SemanticError> {
        self.encode_with_mode(&[text.to_string()], EncodeMode::Query)
            .map(|mut v| v.remove(0))
    }

    pub fn encode_passage(&self, text: &str) -> Result<Vec<f32>, SemanticError> {
        self.encode_with_mode(&[text.to_string()], EncodeMode::Passage)
            .map(|mut v| v.remove(0))
    }

    pub fn encode_batch_mode(
        &self,
        texts: &[String],
        mode: EncodeMode,
    ) -> Result<Vec<Vec<f32>>, SemanticError> {
        self.encode_with_mode(texts, mode)
    }

    /// Encode one passage and report where the time went.
    pub fn encode_passage_timed(
        &self,
        text: &str,
    ) -> Result<(Vec<f32>, EncodeStages), SemanticError> {
        let mut stages = EncodeStages::default();
        let vectors =
            self.encode_inner(&[text.to_string()], EncodeMode::Passage, Some(&mut stages))?;
        Ok((vectors.into_iter().next().unwrap_or_default(), stages))
    }

    fn encode_with_mode(
        &self,
        texts: &[String],
        mode: EncodeMode,
    ) -> Result<Vec<Vec<f32>>, SemanticError> {
        self.encode_inner(texts, mode, None)
    }

    fn encode_inner(
        &self,
        texts: &[String],
        mode: EncodeMode,
        mut stages: Option<&mut EncodeStages>,
    ) -> Result<Vec<Vec<f32>>, SemanticError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let started = std::time::Instant::now();
        let prefix = match mode {
            EncodeMode::Query => self.spec.query_prefix.as_str(),
            EncodeMode::Passage => self.spec.passage_prefix.as_str(),
        };
        let prepared: Vec<String> = texts.iter().map(|t| format!("{prefix}{t}")).collect();
        let encoded = self
            .tokenizer
            .encode_batch(prepared, true)
            .map_err(|e| SemanticError::Tokenization(e.to_string()))?;
        let tokenize_elapsed = started.elapsed().as_secs_f64() * 1e6;
        if let Some(stages) = stages.as_mut() {
            stages.tokenize_us = tokenize_elapsed;
        }

        let limit = self.max_tokens.min(self.spec.max_tokens).max(1);
        let mut truncated = 0usize;
        let mut max_len = 0usize;
        for encoding in &encoded {
            let len = encoding.get_ids().len();
            if len > limit {
                truncated += 1;
            }
            max_len = max_len.max(len.min(limit));
        }
        let max_len = max_len.max(1);
        let batch = encoded.len();
        let mut tokens = 0usize;
        if truncated > 0 {
            self.truncated_inputs
                .fetch_add(truncated as u64, Ordering::Relaxed);
        }

        let tensors_started = std::time::Instant::now();
        let mut ids = vec![0i64; batch * max_len];
        let mut mask = vec![0i64; batch * max_len];
        for (row, encoding) in encoded.iter().enumerate() {
            let available = encoding.get_ids().len().min(max_len);
            tokens += available;
            for col in 0..available {
                ids[row * max_len + col] = encoding.get_ids()[col] as i64;
                mask[row * max_len + col] = encoding.get_attention_mask()[col] as i64;
            }
        }

        let shape = vec![batch, max_len];
        let ids_tensor = ort::value::Tensor::from_array((shape.clone(), ids))
            .map_err(|e| SemanticError::Inference(format!("input_ids tensor: {e}")))?;
        let mask_tensor = ort::value::Tensor::from_array((shape.clone(), mask.clone()))
            .map_err(|e| SemanticError::Inference(format!("attention_mask tensor: {e}")))?;

        // `multilingual-e5-small` exports a `token_type_ids` input that must be
        // supplied explicitly (all zeros). Omitting it makes the graph fail to
        // run rather than silently defaulting, which is the behaviour we want.
        let type_tensor =
            ort::value::Tensor::from_array((shape.clone(), vec![0i64; batch * max_len]))
                .map_err(|e| SemanticError::Inference(format!("token_type_ids tensor: {e}")))?;

        let mut inputs: Vec<(&str, ort::value::Value)> = Vec::new();
        for name in &self.input_names {
            match name.as_str() {
                "input_ids" => inputs.push(("input_ids", ids_tensor.clone().into())),
                "attention_mask" => inputs.push(("attention_mask", mask_tensor.clone().into())),
                "token_type_ids" => inputs.push(("token_type_ids", type_tensor.clone().into())),
                other => {
                    return Err(SemanticError::UnsupportedOutput {
                        name: other.to_string(),
                        detail: "encoder expects an input this backend does not supply".into(),
                    })
                }
            }
        }
        if let Some(stages) = stages.as_mut() {
            stages.tensor_us = tensors_started.elapsed().as_secs_f64() * 1e6;
            stages.tokens = tokens;
            stages.truncated_tokens = truncated;
        }

        // Round-robin over the pool. A single-session configuration is exactly
        // the old serialized behaviour and remains available for comparison.
        let index = self.next_session.fetch_add(1, Ordering::Relaxed) % self.sessions.len();
        let inference_started = std::time::Instant::now();
        let mut session = self.sessions[index].lock();
        let outputs = session
            .run(inputs)
            .map_err(|e| SemanticError::Inference(e.to_string()))?;
        let inference_elapsed = inference_started.elapsed().as_secs_f64() * 1e6;
        if let Some(stages) = stages.as_mut() {
            stages.inference_us = inference_elapsed;
        }

        let pool_started = std::time::Instant::now();
        let hidden = outputs
            .get("last_hidden_state")
            .or_else(|| outputs.get("token_embeddings"))
            .ok_or_else(|| SemanticError::UnsupportedOutput {
                name: "last_hidden_state".into(),
                detail: "encoder produced no hidden state".into(),
            })?;
        let (h_shape, data) = hidden
            .try_extract_tensor::<f32>()
            .map_err(|e| SemanticError::Inference(format!("hidden state: {e}")))?;
        let dims: Vec<usize> = h_shape.iter().map(|d| *d as usize).collect();
        let data = data.to_vec();
        if dims.len() != 3 || dims[0] != batch || dims[1] != max_len {
            return Err(SemanticError::UnsupportedOutput {
                name: "last_hidden_state".into(),
                detail: format!("unexpected shape {dims:?} for batch {batch} x {max_len}"),
            });
        }
        let hidden_size = dims[2];
        if hidden_size != self.dimension {
            return Err(SemanticError::Manifest {
                slug: self.model_id.clone(),
                detail: format!(
                    "manifest declares dimension {} but the graph emits {}",
                    self.dimension, hidden_size
                ),
            });
        }

        let mut out = Vec::with_capacity(batch);
        for row in 0..batch {
            let mut vector = vec![0f32; hidden_size];
            let mut count = 0f32;
            for col in 0..max_len {
                if mask[row * max_len + col] == 0 {
                    continue;
                }
                let base = (row * max_len + col) * hidden_size;
                let slice = &data[base..base + hidden_size];
                match self.spec.pooling {
                    Pooling::AttentionMaskedMean => {
                        for (dst, src) in vector.iter_mut().zip(slice) {
                            *dst += *src;
                        }
                        count += 1.0;
                    }
                    Pooling::Cls => {
                        if col == 0 {
                            vector.copy_from_slice(slice);
                        }
                        count = 1.0;
                    }
                }
            }
            if count > 0.0 {
                for value in vector.iter_mut() {
                    *value /= count;
                }
            }
            if self.spec.normalize {
                l2_normalize(&mut vector);
            }
            out.push(vector);
        }
        if let Some(stages) = stages.as_mut() {
            stages.pooling_us = pool_started.elapsed().as_secs_f64() * 1e6;
            stages.total_us = started.elapsed().as_secs_f64() * 1e6;
        }
        Ok(out)
    }
}

#[cfg(feature = "onnx")]
impl SemanticEncoder for E5OnnxEncoder {
    fn model_id(&self) -> &str {
        &self.model_id
    }

    fn dimension(&self) -> usize {
        self.dimension
    }

    fn encode(&self, text: &str) -> Result<Vec<f32>, SemanticError> {
        self.encode_passage(text)
    }

    fn encode_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, SemanticError> {
        self.encode_with_mode(texts, EncodeMode::Passage)
    }
}

#[cfg(feature = "onnx")]
pub(crate) fn build_session(
    path: &Path,
    threads: usize,
) -> Result<ort::session::Session, SemanticError> {
    let builder = ort::session::Session::builder().map_err(|e| SemanticError::Session {
        path: path.display().to_string(),
        detail: e.to_string(),
    })?;
    builder
        .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level3)
        .and_then(|b| b.with_intra_threads(threads.max(1)))
        .and_then(|b| b.commit_from_file(path))
        .map_err(|e| SemanticError::Session {
            path: path.display().to_string(),
            detail: e.to_string(),
        })
}

pub fn l2_normalize(vector: &mut [f32]) {
    let norm: f32 = vector.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 1e-12 {
        for value in vector.iter_mut() {
            *value /= norm;
        }
    }
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
