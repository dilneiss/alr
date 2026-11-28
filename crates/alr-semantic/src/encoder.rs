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

#[cfg(feature = "onnx")]
pub struct E5OnnxEncoder {
    model_id: String,
    dimension: usize,
    spec: EncoderSpec,
    tokenizer: Tokenizer,
    session: Mutex<ort::session::Session>,
    input_names: Vec<String>,
    threads: usize,
}

#[cfg(feature = "onnx")]
impl E5OnnxEncoder {
    /// Load from a verified model store entry. Refuses unverified bytes.
    pub fn load(store: &ModelStore, slug: &str, threads: usize) -> Result<Self, SemanticError> {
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
        let session = build_session(&model_path, threads)?;
        let input_names = session
            .inputs
            .iter()
            .map(|i| i.name.to_string())
            .collect::<Vec<_>>();
        Ok(Self {
            model_id: format!("{}@{}", manifest.repo, &manifest.revision[..12]),
            dimension: spec.dimension,
            spec,
            tokenizer,
            session: Mutex::new(session),
            input_names,
            threads,
        })
    }

    pub fn threads(&self) -> usize {
        self.threads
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

    fn encode_with_mode(
        &self,
        texts: &[String],
        mode: EncodeMode,
    ) -> Result<Vec<Vec<f32>>, SemanticError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let prefix = match mode {
            EncodeMode::Query => self.spec.query_prefix.as_str(),
            EncodeMode::Passage => self.spec.passage_prefix.as_str(),
        };
        let prepared: Vec<String> = texts.iter().map(|t| format!("{prefix}{t}")).collect();
        let encoded = self
            .tokenizer
            .encode_batch(prepared, true)
            .map_err(|e| SemanticError::Tokenization(e.to_string()))?;

        let max_len = encoded
            .iter()
            .map(|e| e.get_ids().len())
            .max()
            .unwrap_or(0)
            .min(self.spec.max_tokens);
        let batch = encoded.len();

        let mut ids = vec![0i64; batch * max_len];
        let mut mask = vec![0i64; batch * max_len];
        for (row, encoding) in encoded.iter().enumerate() {
            let tokens = encoding.get_ids().len().min(max_len);
            for col in 0..tokens {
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

        let mut session = self.session.lock();
        let outputs = session
            .run(inputs)
            .map_err(|e| SemanticError::Inference(e.to_string()))?;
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
