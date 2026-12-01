# Embedding Providers and Normalization (alr-memory)

## 1. Overview

In Phase 2.5, ALR evolved to support both in-memory providers for offline tests and deterministic CI, and real embedding providers through OpenAI-compatible REST APIs (OpenAI `text-embedding-3-small`, Ollama, vLLM, LMStudio).

## 2. The `EmbeddingProvider` Abstraction

The domain works strictly through the trait:

```rust
#[async_trait]
pub trait EmbeddingProvider: Send + Sync {
    async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>>;
    fn dimension(&self) -> usize;
}
```

## 3. Implementations

* **`MockEmbeddingProvider`**:
  * Used for unit tests, integration tests and offline benchmarks.
  * Produces 64-dimensional vector representations with semantic clusters anchored on topics (`reembolso`, `duplicidade`, `senha`, `cancelamento`).
  * Applies strict Euclidean $L_2$ normalization.

* **`OpenAICompatibleEmbeddingProvider`**:
  * Connects to HTTP endpoints compatible with `/embeddings`.
  * Strictly validates the returned dimension against the configured dimension.
  * Reorders results by index to preserve the correspondence with the input list.
  * Applies standardized $L_2$ normalization before returning the vectors.

## 4. Environment Configuration

```env
EMBEDDING_BASE_URL=https://api.openai.com/v1
EMBEDDING_API_KEY=your-key
EMBEDDING_MODEL=text-embedding-3-small
EMBEDDING_DIMENSIONS=1536
EMBEDDING_TIMEOUT_MS=15000
```