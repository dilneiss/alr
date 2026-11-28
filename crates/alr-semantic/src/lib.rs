//! Native semantic backend for the Autonomous Learning Runtime.
//!
//! The runtime keeps its deterministic fast path; this crate adds *optional*
//! semantic perception on CPU, backed by explicitly installed ONNX artifacts.
//! Nothing here downloads a model implicitly, and nothing here runs unless a
//! verified artifact is present in the model store.
//!
//! Layers:
//! * [`manifest`] — versioned, pinned artifact descriptor (revision, SHA-256,
//!   size, license, tokenizer, pooling, label mapping).
//! * [`store`] — local model store with verification, import, removal and
//!   explicit download.
//! * [`encoder`] — [`encoder::SemanticEncoder`] implementations running ONNX
//!   transformer encoders on CPU.
//! * [`entailment`] — [`entailment::EntailmentBackend`] for natural language
//!   inference (entailment / contradiction / neutral).

pub mod encoder;
pub mod entailment;
pub mod error;
pub mod manifest;
pub mod store;
pub mod text;

#[cfg(feature = "onnx")]
pub use encoder::E5OnnxEncoder;
pub use encoder::SemanticEncoder;
#[cfg(feature = "onnx")]
pub use entailment::NliOnnxBackend;
pub use entailment::{EntailmentBackend, EntailmentLabel, EntailmentResult};
pub use error::SemanticError;
pub use manifest::{EncoderSpec, Family, FileCheck, ModelFile, ModelManifest, Verification};
pub use store::ModelStore;
pub use text::semantic_query_text;

/// Engine version reported by every artifact produced with this backend, so a
/// measurement can be tied to the code that produced it.
pub const SEMANTIC_ENGINE_VERSION: &str = "alr-semantic-v4";
