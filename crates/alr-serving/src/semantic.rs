//! Optional semantic layer (feature `semantic`).
//!
//! This module exposes the verified local encoder that `alr-semantic` already
//! provides. It is *not* wired into the decision path: V8.1 measured semantic
//! reranking on `Choice` and rejected it (28.2 % vs 53.0 % lexical), so the
//! canonical decision semantics stay lexical and exact-preserving. What the
//! semantic build adds is an explicitly callable, authenticated embedding
//! surface backed by pinned local artifacts — no model is downloaded implicitly
//! and no decision becomes dependent on it.
//!
//! Entailment exposure and semantic escalation remain future work; see the
//! report's limitations section.

#[cfg(feature = "semantic")]
mod enabled {
    use parking_lot::Mutex;
    use serde_json::{json, Value};
    use std::sync::OnceLock;

    fn model_slug() -> String {
        std::env::var("ALR_SEMANTIC_MODEL")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "e5-small".to_string())
    }

    fn encoder() -> Result<&'static Mutex<alr_semantic::E5OnnxEncoder>, String> {
        static ENCODER: OnceLock<Result<Mutex<alr_semantic::E5OnnxEncoder>, String>> =
            OnceLock::new();
        let cell = ENCODER.get_or_init(|| {
            let store = alr_semantic::ModelStore::from_env();
            alr_semantic::E5OnnxEncoder::load(&store, &model_slug(), 2)
                .map(Mutex::new)
                .map_err(|e| e.to_string())
        });
        match cell {
            Ok(encoder) => Ok(encoder),
            Err(error) => Err(error.clone()),
        }
    }

    /// Local model inventory. Does not load weights.
    pub fn status() -> Value {
        let store = alr_semantic::ModelStore::from_env();
        let models = match store.list() {
            Ok(manifests) => manifests
                .into_iter()
                .map(|m| {
                    json!({
                        "slug": m.slug,
                        "family": format!("{:?}", m.family),
                        "revision": m.revision,
                        "license": m.license,
                        "dimension": m.encoder.as_ref().map(|e| e.dimension),
                    })
                })
                .collect::<Vec<_>>(),
            Err(error) => {
                return json!({
                    "status": "unavailable",
                    "root": store.root().display().to_string(),
                    "error": error.to_string(),
                });
            }
        };
        let loaded = encoder().is_ok();
        json!({
            "status": if loaded { "ready" } else { "unavailable" },
            "engine": "alr-semantic-v4",
            "root": store.root().display().to_string(),
            "model": model_slug(),
            "encoder_loaded": loaded,
            "models": models,
            "decision_dependency": false,
            "note": "Semantic embeddings are opt-in and never required for a local decision.",
        })
    }

    /// Encode one text with the verified local encoder.
    pub fn embed(text: &str, as_query: bool) -> Result<Value, String> {
        if text.trim().is_empty() {
            return Err("`text` must not be empty".to_string());
        }
        let guard = encoder()?;
        let encoder = guard.lock();
        let vector = if as_query {
            encoder.encode_query(text)
        } else {
            encoder.encode_passage(text)
        }
        .map_err(|e| e.to_string())?;
        Ok(json!({
            "model": model_slug(),
            "engine": "alr-semantic-v4",
            "prefix": if as_query { "query" } else { "passage" },
            "dimension": vector.len(),
            "l2_normalized": true,
            "embedding": vector,
        }))
    }
}

#[cfg(feature = "semantic")]
pub use enabled::{embed, status};

/// `true` when this build links the local semantic encoder.
pub const LINKED: bool = cfg!(feature = "semantic");
