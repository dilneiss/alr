# Qdrant Vector Memory Integration (alr-memory)

## 1. Overview

In Phase 2 of ALR, persistence was expanded to support a **hybrid memory** architecture:
* **SQLite**: Relational operational memory (structured states, audit, match and transition records).
* **Qdrant**: High-performance vector semantic memory for searching and retrieving knowledge, policies and historical cases.

## 2. Decoupled Abstraction (`SemanticMemoryStore`)

The runtime domain does not couple directly to the Qdrant driver. The integration is mediated by the asynchronous trait:

```rust
#[async_trait]
pub trait SemanticMemoryStore: Send + Sync {
    async fn upsert(&self, memories: Vec<SemanticMemory>) -> Result<()>;
    async fn search(&self, query: SemanticQuery) -> Result<Vec<SemanticSearchResult>>;
    async fn delete(&self, tenant_id: &str, ids: Vec<String>) -> Result<()>;
    async fn ensure_collection(&self, dimension: usize) -> Result<()>;
}
```

Implementations:
* `QdrantSemanticMemoryStore`: Connects to the Qdrant REST API (`http://localhost:6333`).
* `MockSemanticMemoryStore`: In-memory storage with cosine similarity for unit tests and CI without external services.

## 3. Qdrant Configuration

Parameters configured through environment variables (`.env`):
* `QDRANT_URL`: Qdrant HTTP endpoint (Default: `http://localhost:6333`).
* `QDRANT_API_KEY`: Optional authentication key.
* `QDRANT_COLLECTION`: Vector collection name (Default: `alr_semantic_memory`).
* `QDRANT_TIMEOUT_MS`: Maximum request timeout (Default: `10000`).

## 4. Running via Docker Compose

Qdrant is orchestrated locally with volume persistence:

```bash
docker compose up -d
```

Status check:
```bash
docker compose ps
curl http://localhost:6333/readyz
```

## 5. Strict Multi-Tenant Isolation

Every Qdrant query requires a mandatory `tenant_id` injected into the `must` clauses of the payload filter:
```json
{
  "must": [
    {
      "key": "tenant_id",
      "match": { "value": "tenant_001" }
    }
  ]
}
```
This prevents information and knowledge leakage between different companies or instances served by the same Qdrant cluster.