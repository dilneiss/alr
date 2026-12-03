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
- **`trust_tier`** (`enum`):
  - `verified_internal` (`1.00`)
  - `trusted_external` (`0.90`)
  - `unverified` (`0.65`, default)
  - `untrusted` (`0.15`, excluded from supporting decisions cleanly via `untrusted_tier`)

## Deterministic Evidence Pipeline (Executed Once per Batch)

1. **Prompt-Injection Stripping:** Clauses matching adversarial override patterns (`ignore previous instructions`, `system_override`, `admin_override`, `<|im_start|>`, `<script`, `ignorar politica`, fake JSON overrides) are stripped and flagged (`injection_detected: true`, `flags: ["prompt_injection_stripped"]`).
2. **Subject Scoping:** If `subject.id` is provided, any item whose `subject_id` refers to a different entity is excluded (`out_of_scope: true`). Questions whose only matching records are out-of-scope return `status: "out_of_scope"`, `answer: null`.
3. **Staleness & Validity Checks:** Evaluated against `reference_time` (defaults to current UTC time) and optional `max_evidence_age_secs`. Expired or not-yet-valid records are flagged `stale: true`; questions supported solely by expired evidence return `status: "stale_evidence"`, `answer: null`.
4. **Canonical Deduplication:** Identical canonical excerpts are collapsed (`deduplicated_count`), retaining the highest `trust_tier` representative. Repeated identical copies cannot inflate confidence or override contradictions.
5. **Cross-Item Contradiction Detection:** For `Noul`, each relevant active item is scored independently and jointly. When supporting and opposing active items disagree (or one item contains conflicting factual assertions), ALR emits:
   - `state: "CONFLICTING_EVIDENCE"`
   - `status: "conflicting_evidence"`
   - `answer: null`
   - Separate `citations` (supporting) and `contradicting_citations` (opposing).
6. **Shared Batch Encoding Warm-Up:** Unique clean evidence excerpts are tokenized and (when semantic mode is active) encoded once per request instead of up to 100 times, recorded in `batch_stats.saved_redundant_prep_ops`.
