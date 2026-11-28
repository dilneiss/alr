//! Natural language inference backend.
//!
//! The model answers a three-way question — does the premise entail, contradict
//! or remain neutral towards the hypothesis — and this layer refuses to invent
//! a mapping for it. Index 0 is *not* assumed to be entailment: the order comes
//! from the model configuration and is stored in the manifest.

#[cfg(feature = "onnx")]
use crate::encoder::build_session;
use crate::error::SemanticError;
#[cfg(feature = "onnx")]
use crate::store::ModelStore;
#[cfg(feature = "onnx")]
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
#[cfg(feature = "onnx")]
use std::time::Instant;
#[cfg(feature = "onnx")]
use tokenizers::Tokenizer;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntailmentLabel {
    Entailment,
    Contradiction,
    Neutral,
}

impl EntailmentLabel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Entailment => "entailment",
            Self::Contradiction => "contradiction",
            Self::Neutral => "neutral",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntailmentResult {
    pub label: EntailmentLabel,
    /// Probability per label, keyed by label name.
    pub probabilities: BTreeMap<String, f64>,
    pub logits: Vec<f64>,
    pub model_id: String,
    pub latency_micros: u128,
}

impl EntailmentResult {
    pub fn probability(&self, label: EntailmentLabel) -> f64 {
        self.probabilities
            .get(label.as_str())
            .copied()
            .unwrap_or(0.0)
    }
}

pub trait EntailmentBackend: Send + Sync {
    fn model_id(&self) -> &str;
    fn infer(&self, premise: &str, hypothesis: &str) -> Result<EntailmentResult, SemanticError>;
    fn infer_batch(
        &self,
        pairs: &[(String, String)],
    ) -> Result<Vec<EntailmentResult>, SemanticError>;
}

#[cfg(feature = "onnx")]
pub struct NliOnnxBackend {
    model_id: String,
    tokenizer: Tokenizer,
    session: Mutex<ort::session::Session>,
    labels: Vec<String>,
    max_tokens: usize,
}

#[cfg(feature = "onnx")]
impl NliOnnxBackend {
    pub fn load(store: &ModelStore, slug: &str, threads: usize) -> Result<Self, SemanticError> {
        let manifest = store.require_verified(slug)?;
        let labels = manifest
            .labels
            .clone()
            .ok_or_else(|| SemanticError::Manifest {
                slug: slug.to_string(),
                detail: "not an entailment model".into(),
            })?;
        let model_path = store.file_path(slug, "model.onnx");
        let tokenizer_path = store.file_path(slug, "tokenizer.json");
        let tokenizer = Tokenizer::from_file(&tokenizer_path).map_err(|e| {
            SemanticError::Tokenization(format!("{}: {e}", tokenizer_path.display()))
        })?;
        let session = build_session(&model_path, threads)?;
        Ok(Self {
            model_id: format!("{}@{}", manifest.repo, &manifest.revision[..12]),
            tokenizer,
            session: Mutex::new(session),
            labels,
            max_tokens: 512,
        })
    }

    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    fn run_pairs(
        &self,
        pairs: &[(String, String)],
    ) -> Result<Vec<EntailmentResult>, SemanticError> {
        if pairs.is_empty() {
            return Ok(Vec::new());
        }
        let inputs: Vec<(String, String)> = pairs.to_vec();
        let encoded = self
            .tokenizer
            .encode_batch(inputs, true)
            .map_err(|e| SemanticError::Tokenization(e.to_string()))?;
        let max_len = encoded
            .iter()
            .map(|e| e.get_ids().len())
            .max()
            .unwrap_or(0)
            .min(self.max_tokens);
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
        let mask_tensor = ort::value::Tensor::from_array((shape, mask))
            .map_err(|e| SemanticError::Inference(format!("attention_mask tensor: {e}")))?;

        let started = Instant::now();
        let mut session = self.session.lock();
        let outputs = session
            .run(ort::inputs![
                "input_ids" => ids_tensor,
                "attention_mask" => mask_tensor,
            ])
            .map_err(|e| SemanticError::Inference(e.to_string()))?;
        let elapsed = started.elapsed().as_micros();
        let logits = outputs
            .get("logits")
            .ok_or_else(|| SemanticError::UnsupportedOutput {
                name: "logits".into(),
                detail: "NLI graph produced no logits".into(),
            })?;
        let (l_shape, data) = logits
            .try_extract_tensor::<f32>()
            .map_err(|e| SemanticError::Inference(format!("logits: {e}")))?;
        let dims: Vec<usize> = l_shape.iter().map(|d| *d as usize).collect();
        if dims != [batch, self.labels.len()] {
            return Err(SemanticError::UnsupportedOutput {
                name: "logits".into(),
                detail: format!("shape {dims:?} does not match {} labels", self.labels.len()),
            });
        }
        let per_item_micros = elapsed / batch as u128;
        let mut results = Vec::with_capacity(batch);
        for row in 0..batch {
            let slice = &data[row * self.labels.len()..(row + 1) * self.labels.len()];
            let probabilities = softmax(slice);
            let mut best = 0usize;
            for (idx, p) in probabilities.iter().enumerate() {
                if *p > probabilities[best] {
                    best = idx;
                }
            }
            let label = match self.labels[best].to_ascii_lowercase() {
                ref l if l.contains("entail") => EntailmentLabel::Entailment,
                ref l if l.contains("contradict") => EntailmentLabel::Contradiction,
                _ => EntailmentLabel::Neutral,
            };
            let map = self
                .labels
                .iter()
                .zip(probabilities.iter())
                .map(|(name, p)| (name.to_ascii_lowercase(), *p))
                .collect::<BTreeMap<_, _>>();
            results.push(EntailmentResult {
                label,
                probabilities: map,
                logits: slice.iter().map(|v| *v as f64).collect(),
                model_id: self.model_id.clone(),
                latency_micros: per_item_micros,
            });
        }
        Ok(results)
    }
}

#[cfg(feature = "onnx")]
impl EntailmentBackend for NliOnnxBackend {
    fn model_id(&self) -> &str {
        &self.model_id
    }

    fn infer(&self, premise: &str, hypothesis: &str) -> Result<EntailmentResult, SemanticError> {
        let mut out = self.run_pairs(&[(premise.to_string(), hypothesis.to_string())])?;
        out.pop()
            .ok_or_else(|| SemanticError::Inference("empty NLI batch".into()))
    }

    fn infer_batch(
        &self,
        pairs: &[(String, String)],
    ) -> Result<Vec<EntailmentResult>, SemanticError> {
        self.run_pairs(pairs)
    }
}

/// Numerically stable softmax over raw logits.
pub fn softmax(logits: &[f32]) -> Vec<f64> {
    if logits.is_empty() {
        return Vec::new();
    }
    let max = logits.iter().cloned().fold(f32::NEG_INFINITY, f32::max) as f64;
    let exps: Vec<f64> = logits.iter().map(|l| ((*l as f64) - max).exp()).collect();
    let sum: f64 = exps.iter().sum();
    if sum <= 0.0 || !sum.is_finite() {
        return vec![1.0 / logits.len() as f64; logits.len()];
    }
    exps.into_iter().map(|e| e / sum).collect()
}

/// Convenience: does `path` look like a verified model directory? Used by the
/// CLI to distinguish "not installed" from "installed but corrupt".
pub fn model_present(path: &Path) -> bool {
    path.join("manifest.json").is_file()
}
