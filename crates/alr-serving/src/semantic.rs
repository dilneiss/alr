//! Optional semantic layer (feature `semantic`).
//!
//! The verified local encoder is exposed in two ways:
//!
//! * `/v1/semantic/status` and `/v1/semantic/embed` for explicit embedding;
//! * the cascade's last local tier, where a borderline artifact decision is
//!   checked against candidate descriptions with cosine similarity.
//!
//! The canonical `/v1/systemone`, `/api/v1/decisions` and sparse artifact paths
//! remain independent of ONNX: the minimal build does not link this module at
//! all, and a failed encoder load degrades to an explicit abstention instead of
//! bypassing verification.

#[cfg(feature = "semantic")]
mod enabled {
    use alr_semantic::encoder::EncoderOptions;
    use alr_semantic::SemanticEncoder;
    use parking_lot::Mutex;
    use serde::Serialize;
    use serde_json::{json, Value};
    use std::sync::OnceLock;

    fn model_slug() -> String {
        std::env::var("ALR_SEMANTIC_MODEL")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "e5-small".to_string())
    }

    fn env_usize(name: &str, default: usize) -> Result<usize, String> {
        match std::env::var(name) {
            Ok(raw) if !raw.trim().is_empty() => raw
                .trim()
                .parse::<usize>()
                .map_err(|_| format!("{name} must be an integer, got `{raw}`")),
            _ => Ok(default),
        }
    }

    fn options() -> Result<EncoderOptions, String> {
        let threads = env_usize("ALR_SEMANTIC_THREADS", 2)?;
        let sessions = env_usize("ALR_SEMANTIC_SESSIONS", 2)?;
        let max_tokens = env_usize("ALR_SEMANTIC_MAX_TOKENS", 512)?;
        if !(1..=16).contains(&threads) {
            return Err(format!("ALR_SEMANTIC_THREADS {threads} is outside 1..=16"));
        }
        if !(1..=16).contains(&sessions) {
            return Err(format!(
                "ALR_SEMANTIC_SESSIONS {sessions} is outside 1..=16"
            ));
        }
        if !(8..=512).contains(&max_tokens) {
            return Err(format!(
                "ALR_SEMANTIC_MAX_TOKENS {max_tokens} is outside 8..=512"
            ));
        }
        Ok(EncoderOptions::new(threads, sessions, max_tokens))
    }

    /// Semantic escalation switch. The cascade records a skip, never an implicit
    /// acceptance, when this is off or the encoder is unavailable.
    pub fn escalation_enabled() -> bool {
        std::env::var("ALR_SEMANTIC_ESCALATION")
            .map(|raw| {
                !matches!(
                    raw.trim().to_ascii_lowercase().as_str(),
                    "0" | "false" | "off"
                )
            })
            .unwrap_or(true)
    }

    pub fn accept_similarity() -> f64 {
        std::env::var("ALR_SEMANTIC_ACCEPT_SIM")
            .ok()
            .and_then(|raw| raw.trim().parse::<f64>().ok())
            .filter(|value| (0.0..=1.0).contains(value))
            .unwrap_or(0.80)
    }

    fn encoder() -> Result<&'static Mutex<alr_semantic::E5OnnxEncoder>, String> {
        static ENCODER: OnceLock<Result<Mutex<alr_semantic::E5OnnxEncoder>, String>> =
            OnceLock::new();
        let cell = ENCODER.get_or_init(|| {
            let options = options()?;
            let store = alr_semantic::ModelStore::from_env();
            alr_semantic::E5OnnxEncoder::load_with_options(&store, &model_slug(), options)
                .map(Mutex::new)
                .map_err(|e| e.to_string())
        });
        match cell {
            Ok(encoder) => Ok(encoder),
            Err(error) => Err(error.clone()),
        }
    }

    /// Local model inventory and installed encoder state. Does not load weights
    /// unless an inference has already happened.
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
        let options = options();
        let loaded = encoder().is_ok();
        let loaded_state = encoder().ok().map(|encoder| {
            let encoder = encoder.lock();
            json!({
                "model_id": encoder.model_id(),
                "sessions": encoder.sessions(),
                "threads": encoder.threads(),
                "max_tokens": encoder.max_tokens(),
                "truncated_inputs": encoder.truncated_inputs(),
            })
        });
        json!({
            "status": if loaded { "ready" } else { "unavailable" },
            "engine": "alr-semantic-v4",
            "root": store.root().display().to_string(),
            "model": model_slug(),
            "encoder_loaded": loaded,
            "encoder": loaded_state,
            "options": options.as_ref().ok().map(|o| json!({
                "threads": o.threads,
                "sessions": o.sessions,
                "max_tokens": o.max_tokens,
            })),
            "options_error": options.err(),
            "escalation_enabled": escalation_enabled(),
            "accept_similarity": accept_similarity(),
            "models": models,
            "decision_dependency": false,
            "note": "Semantic embeddings are opt-in; a failed load causes explicit abstention, not an unverified decision.",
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

    #[derive(Debug, Clone, Serialize)]
    pub struct SemanticMatch {
        pub model: String,
        pub best_index: usize,
        pub best_similarity: f64,
        pub second_similarity: f64,
        pub margin: f64,
        pub candidates: usize,
    }

    /// Compare one query against candidate descriptions. Used only after the
    /// compiled tiers could not settle the decision.
    pub fn best_candidate(text: &str, candidates: &[String]) -> Result<SemanticMatch, String> {
        if text.trim().is_empty() {
            return Err("`text` must not be empty".to_string());
        }
        if candidates.is_empty() {
            return Err("at least one candidate description is required".to_string());
        }
        if candidates.len() > 64 {
            return Err("at most 64 candidate descriptions are supported".to_string());
        }
        let guard = encoder()?;
        let encoder = guard.lock();
        let query = encoder.encode_query(text).map_err(|e| e.to_string())?;
        let vectors = encoder
            .encode_batch_mode(candidates, alr_semantic::encoder::EncodeMode::Passage)
            .map_err(|e| e.to_string())?;
        if vectors.len() != candidates.len() {
            return Err("encoder returned a different number of vectors".to_string());
        }
        let mut scored: Vec<(usize, f64)> = vectors
            .iter()
            .enumerate()
            .map(|(index, vector)| (index, alr_semantic::encoder::cosine(&query, vector) as f64))
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let (best_index, best_similarity) = scored[0];
        let second_similarity = scored.get(1).map(|(_, s)| *s).unwrap_or(0.0);
        Ok(SemanticMatch {
            model: encoder.model_id().to_string(),
            best_index,
            best_similarity,
            second_similarity,
            margin: (best_similarity - second_similarity).max(0.0),
            candidates: candidates.len(),
        })
    }
}

#[cfg(feature = "semantic")]
pub use enabled::{accept_similarity, best_candidate, embed, escalation_enabled, status};

/// `true` when this build links the local semantic encoder.
pub const LINKED: bool = cfg!(feature = "semantic");
