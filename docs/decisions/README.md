# ALR Decisions (`POST /v1/decisions` | MCP `alr.decisions.evaluate` | `alr decisions`)

**Retrieve from anywhere. Reason locally. Learn from verified knowledge. Preserve uncertainty. Decide reliably.**

**ALR Decisions** is a provider-agnostic, strictly CPU-only, evidence-grounded structured decision API over ALR's canonical primitives (`Choice`, `Noul`, and `Score`), governance controls, and verified calibration layer.

---

## Key Capabilities

1. **Named Multi-Question Batching (`1..=100`):** Evaluate heterogeneous sets of `Choice` (`2..=255` options), `Noul` (`TRUE`, `FALSE`, `UNKNOWN`, `CONFLICTING_EVIDENCE`), and `Score` (`2..=10` ordinal levels with cumulative probabilities and 80% intervals) over shared evidence in one atomic request.
2. **Typed Evidence Provenance & Isolation:** First-class `Subject` + `DecisionEvidenceItem` (`id`, `source_type`, `uri`, `sha256`, `excerpt`, `subject_id`, `published_at`, `retrieved_at`, `trust_tier`, `valid_from`, `valid_until`). Enforces canonical deduplication, staleness/expiration checks, cross-entity scope isolation, and prompt-injection neutralization.
3. **100% Local CPU Execution:** Runs with zero remote LLM calls per request and zero GPU/CUDA/PyTorch runtime dependencies. Repeated evidence normalization, tokenization, and optional semantic encoding happen once per batch.
4. **Honest Uncertainty & Exa Decisions Interoperability:** Never coerces `UNKNOWN` or contradictory evidence into `false` or invented confidence. Supports `compatibility: "exa_decisions"` / `exa_boolean_nullable` nullable boolean refusal mapping alongside explicit `CONFLICTING_EVIDENCE` and `stale_evidence` attribution.
5. **Governance & Consistency:** Inherits `alr-serve` bearer auth, tenant isolation, restore quarantine (`423 Locked`), continual adapter revocation checks, `strong` single-generation consistency (`409 Conflict`), and `action_authorized: false`.

---

## Comparison vs Exa Decisions (Public Reference Study)

| Capability | Exa Decisions (Public Reference) | ALR Decisions (V9.8) |
|---|---|---|
| Primary Execution | Cloud / JEV hosted inference | 100% Local CPU Rust runtime (`alr-models` + `alr-serving`) |
| Typed Question Primitives | Choice, Boolean, Score/Ordinal | Choice (`2..=255`), 4-state Noul (`TRUE`/`FALSE`/`UNKNOWN`/`CONFLICTING_EVIDENCE`), Score (`2..=10`) |
| Batch Multi-Question Request | Up to 100 questions over shared context | Up to 100 named questions over shared pre-encoded evidence (`POST /v1/decisions`) |
| Built-in Web Search / Crawl | Built into commercial platform | Intentionally decoupled; optional external retrieval adapter feeds typed evidence |
| Contradictory Evidence | Nullable/uncertain boolean or abstention | Explicit `CONFLICTING_EVIDENCE` state + separate `citations` & `contradicting_citations` |
| Order & ID Invariance (Choice) | Hosted black-box prompting | Canonical slot-sorted scoring guarantees candidate order & label-ID invariance |
| Ordinal Interval & Monotonicity | Model confidence output | Cumulative PAVA monotone probability projection + 80% intervals (`calibrated_probability` is `null` unless verified) |
| Continual Learning & Governance | Prompt engineering / fine-tuning cycle | Scoped CPU prototype adaptation + held-out OOD validation + cryptographic revocation |
| Autonomous External Side Effects | Advisory API output | Strictly advisory (`action_authorized: false` everywhere) |

---

## Documents in This Section

- [api-reference.md](api-reference.md) — REST, MCP, CLI contracts, request/response fields, HTTP status codes
- [evidence-model.md](evidence-model.md) — Provenance model, trust tiers, dedup, staleness, scope, conflict attribution
- [security.md](security.md) — Trust boundaries, injection stripping, bounds, quarantine, compatibility notes
- [examples.md](examples.md) — End-to-end runnable curl, CLI, Python, JS/TS, PHP/Laravel, Rust, and MCP recipes
- [decisions-request.schema.json](decisions-request.schema.json) & [decisions-response.schema.json](decisions-response.schema.json) — JSON Schema (2020-12)
- [openapi.yaml](openapi.yaml) — OpenAPI 3.1 contract
