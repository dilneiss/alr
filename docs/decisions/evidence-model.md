# ALR Decisions Evidence & Provenance Model

ALR separates **data** (`evidence[]`, `state`, `subject`) from **control logic** (typed `questions` and server governance policies).

## Typed Evidence Fields (`DecisionEvidenceItem`)

- **`id`** (`string`): Caller-assigned unique identifier within the request (`1..=128` chars).
- **`source_type`** (`string`): Origin category (`document`, `web_page`, `database`, `api`, `log`, `kb_article`, `user_context`).
- **`uri`** (`string?`): Traceable URL or internal locator (validated against active-script schemes).
- **`sha256`** (`string?`): Verified 64-hex content hash. Automatically computed from raw excerpt bytes when omitted.
- **`excerpt`** (`string`): Text slice evaluated as `untrusted_input`.
- **`subject_id`** (`string?`): Entity identifier binding this excerpt to a specific `Subject`.
- **`published_at` / `retrieved_at`** (`string?`): RFC3339 / ISO-8601 or `unix:<epoch>` timestamps.
- **`valid_from` / `valid_until`** (`string?`): Explicit temporal validity window.
- **`supersedes`** (`string?`): Explicit predecessor ID in a linear verified internal version chain; never inferred from publication order. Every linked pair must describe the same identified atomic binary property, have matching nonempty subject bindings and source URIs, and declare complete intervals and strictly ordered publication/start times. Availability (the latest of validity start, publication, and optional retrieval) must be nondecreasing along the chain. An explicit reference time is required. Replacement persists after successor expiry; the predecessor remains auditable but is not revived. Forks, cycles, missing predecessors, unverified records and other invalid links invalidate the entire connected component, with `replacement_component_rejected` audit flags. Independent valid components can still apply. Altered source material cannot acquire replacement authority.
- **`trust_tier`** (`enum`):
  - `verified_internal` (`1.00`)
  - `trusted_external` (`0.90`)
  - `unverified` (`0.65`, default)
  - `untrusted` (`0.15`, excluded from supporting decisions cleanly via `untrusted_tier`)

## Deterministic Evidence Pipeline (Executed Once per Batch)

1. **Prompt-Injection Stripping:** Clauses matching adversarial override patterns (`ignore previous instructions`, `system_override`, `admin_override`, `<|im_start|>`, `<script`, `ignorar politica`, fake JSON overrides) are stripped and flagged (`injection_detected: true`, `flags: ["prompt_injection_stripped"]`).
2. **Subject Scoping:** If `subject.id` is provided, an explicit evidence `subject_id` must match the opaque identifier, declared name or declared alias literally (case and accents matter). No linguistic normalization establishes identity. A missing binding remains unspecified and is eligible under the existing policy; an empty or nonmatching explicit binding is excluded (`out_of_scope: true`). Questions whose only matching records are out-of-scope return `status: "out_of_scope"`, `answer: null`. Clients relying on case- or accent-insensitive legacy bindings must send the canonical identifier or declare the intended exact alias. A caller-declared match is not authenticated identity or proof that every assertion in the excerpt concerns that entity.
3. **Staleness & Validity Checks:** A single shared core policy applies across CLI, HTTP and MCP, without rewriting submitted timestamps. Expired or not-yet-valid records and records published/retrieved after an explicit `reference_time` are excluded and flagged `stale: true`. When the reference time is omitted, current UTC time is used with the existing 300-second future-clock-skew allowance. If `max_evidence_age_secs` is configured, publication time (or retrieval time when publication is absent) is required; undated records cannot demonstrate freshness. Age equal to the configured limit is permitted. Invalid calendar dates, timezone offsets and inverted validity windows are rejected at request validation. Questions whose only matching records fail these checks return `status: "stale_evidence"`, `answer: null`.
4. **Canonical Deduplication:** Identical canonical excerpts are collapsed (`deduplicated_count`), retaining the highest `trust_tier` representative. Repeated identical copies cannot inflate confidence or override contradictions.
5. **Cross-Item Contradiction Detection:** For `Noul`, each relevant active item is scored independently and jointly. When supporting and opposing active items disagree (or one item contains conflicting factual assertions), ALR emits:
   - `state: "CONFLICTING_EVIDENCE"`
   - `status: "conflicting_evidence"`
   - `answer: null`
   - Separate `citations` (supporting) and `contradicting_citations` (opposing).
   - For `Score`, explicit factual contradictions with full claim coverage within the bounded eight-record evidence pool veto single- and multi-criteria scoring before numerical inference. Each rubric level is checked separately; mixed relations to distinct dimensions do not by themselves establish a contradiction. The response has `status: "conflicting_evidence"`, a null answer, no score details or probabilities, and separate supporting and opposing citations. This conservative veto is not a semantic sufficiency guarantee. Committed Score citations retain the canonical relation-bearing span; a short span is selected only when the relation and coverage are preserved, otherwise the bounded sanitized record is retained (including conflicts spanning sentences). REST and MCP do not shorten these committed spans again. Sanitized records containing removed directives are not guaranteed to be contiguous substrings of the original source; the source digest still identifies the original record.
   - The shared typed relation engine treats recognized epistemic modal and uncertainty markers in English and Portuguese as contextual rather than committed support or contradiction. A hypothetical correction does not withdraw a prior asserted fact. Normative conditional rules retain their separate interpretation. This lexical safeguard does not establish general-purpose modality understanding or evidence sufficiency.
   - A closed operational-state inventory recognizes short present-tense copular assertions with identical explicit subjects, combining known complementary predicates and explicit negation. Portuguese preverbal `não` is supported for the recognized copulas, with explicitly enumerated feminine and plural predicate forms. Distinct explicit subjects in the same state dimension remain contextual even when record metadata matches. It is not an unrestricted synonym or affix-based inference engine.
6. **Shared Batch Encoding Warm-Up:** Unique clean evidence excerpts are tokenized and (when semantic mode is active) encoded once per request instead of up to 100 times, recorded in `batch_stats.saved_redundant_prep_ops`.
