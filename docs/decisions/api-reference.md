# ALR Decisions API Reference

## Surfaces

| Surface | Invocation | Execution Engine |
|---|---|---|
| **REST** | `POST /v1/decisions` | `alr_serving::decisions::evaluate_decisions_scoped` -> `alr_models::decisions::evaluate_decisions` |
| **MCP (`alr-serve` & `alr mcp`)** | `tools/call` -> `alr.decisions.evaluate` | Identical canonical `evaluate_decisions` service |
| **CLI (offline CPU)** | `alr decisions --input <path-or-json> [--profile balanced] [--risk informational] [--compatibility alr]` | `alr_models::decisions::evaluate_decisions` |

Existing compatibility routes (`/v1/systemone`, `/api/v1/decisions`, `alr.decide`, `alr decide`) remain preserved without breaking changes.

---

## Request Shape (`DecisionsRequest`)

```json
{
  "decisionPrompt": "Evaluate customer dispute evidence for chargeback triage.",
  "subject": {
    "id": "dispute_8841",
    "type": "dispute",
    "name": "Acme Card Dispute"
  },
  "evidence": [
    {
      "id": "ev_ledger_1",
      "source_type": "database",
      "uri": "db://payments/txn_901",
      "excerpt": "Cardholder was billed twice for invoice #901 within 3 seconds.",
      "subject_id": "dispute_8841",
      "trust_tier": "verified_internal",
      "valid_until": "2027-01-01T00:00:00Z"
    }
  ],
  "questions": {
    "action": {
      "type": "choice",
      "instructions": "Select dispute resolution",
      "criteria": {
        "refund_duplicate": "Duplicate billing detected within seconds",
        "deny_dispute": "Valid single charge with signed delivery"
      }
    },
    "is_duplicate_charge": {
      "type": "noul",
      "proposition": "Cardholder was billed twice for invoice #901"
    },
    "severity": {
      "type": "score",
      "criteria": {
        "levels": ["Low routine inquiry", "Moderate fee delay", "High duplicate billing error"],
        "min": 1,
        "max": 3
      }
    }
  },
  "profile": "balanced",
  "risk_class": "financial",
  "consistency": "strong",
  "compatibility": "alr"
}
```

### Question IDs & Structural Limits

- **`questions`**: `1..=100` items (accepts a JSON map `{ "<id>": { ... } }` or array `[ { "id": "<id>", ... } ]`).
- **`question_id`**: Must match `^[A-Za-z0-9_-]{1,64}$`.
- **`Choice` options**: `2..=255` candidate entries (map or array of strings/objects). Labels must be nonblank and unique by exact identity; descriptions must be nonblank. Evaluated canonically independent of candidate ordering or opaque label identifiers. Identical descriptions after trimming outer whitespace trigger abstention with `choice_candidate_identity_guard`, rather than selecting an arbitrary label.
- **`Score` levels**: `2..=10` ordinal levels (single rubric or multi-criteria rubric). Level labels must be unique and nonblank. Explicit numeric anchors must lie within the finite scale and all effective anchors must be strictly ordered in the declared direction. Multi-criteria IDs must be unique and weights positive with a finite sum.
- **`evidence`**: Up to `256` items, max `16 KiB` per excerpt, max `256 KiB` total evidence bytes.
- **`decisionPrompt`**: Max `16 KiB`.
- **JSON depth**: Bounded at `16`.

### Profiles (`profile`)

| Profile | Local CPU Behavior |
|---|---|
| `fast` | Strictly lexical + quantitative + rule guards; disables heavy semantic escalation for sub-millisecond triage. |
| `balanced` | Uses cached V9.5+/V9.7+ sequence encoder + governed continual adapter when an approved artifact is loaded; deterministic fallback otherwise. |
| `deep_local` | Enables full local CPU semantic scoring across active evidence + rubric levels under strict CPU budget limits. |

---

## Response Shape & Error Semantics

For a resolved single-rubric `Score`, `answer` is the continuous expected value on the rubric's scale, while `score_details.level` is the selected ordinal index and `score_details.level_value` is that level's numeric anchor. These values need not be equal. The additive `level_value` field is omitted for abstentions and multi-criteria aggregation. Probabilities retain their canonical level labels; no rounding to the nearest ordinal level is applied to the expected score. Ordinary numeric scores retain three-decimal presentation, with narrow scales preserving their precision and all reported values bounded by the scale.

Score retains its eight-record inference window. Its explicit factual conflict guard checks the wider eligible inventory when the extension fits at most 256 record/criterion-level pairs and 1 MiB of cumulative pair input bytes. If the extension exceeds these bounds, a detected conflict within the original window still returns `conflicting_evidence`; otherwise the response abstains with `refusal_reason: "score_conflict_scope_budget_exhausted"`, a null answer, empty probabilities and no authorization. These limits govern admission to the wider scan, not total request execution time. They do not establish general logical consistency or guarantee detection of implicit contradictions.

| Status Code | Meaning |
|---|---|
| `200 OK` | Batch evaluated cleanly. Check per-question `status` (`resolved`, `uncertain`, `abstained`, `conflicting_evidence`, `stale_evidence`, `out_of_scope`, `refused`). |
| `400 Bad Request` | Invalid question count (`0` / `101`), invalid `question_id`, unsafe URI scheme (`javascript:`, `data:`), Choice `<2`/`>255`, Score `<2`/`>10`, JSON depth `>16`, or unknown `risk_class`. |
| `401 Unauthorized` | Missing or invalid Bearer API key when authentication is enabled. |
| `403 Forbidden` | Tenant isolation violation (`x-alr-tenant` mismatch) or governance restriction. |
| `409 Conflict` | `consistency: "strong"` detected an active artifact generation, commit epoch, continual adapter generation, or revocation transition during batch execution. |
| `413 Payload Too Large` | Evidence count, excerpt size, or total evidence byte cap exceeded. |
| `423 Locked` | Serving runtime is quarantined pending restore reconciliation. |

---

## Citation Polarity

Every entry in `citations` and `contradicting_citations` carries `polarity`, which states what the cited record does to the answer. The vocabulary is **closed**: exactly four wire values exist (`alr_models::decisions::CitationPolarity`).

| `polarity` | Meaning |
|---|---|
| `supporting` | The record supports the resolved answer (`citations`). |
| `contradicting` | The record contradicts the resolved answer (`contradicting_citations`). |
| `conflicting` | The record is internally inconsistent about the proposition. |
| `contextual` | The record is relevant background, neither support nor contradiction. |

`polarity` is a typed enum, not a free-form string: an unknown value is a deserialization error, never a silent fallback. Before V9.9 the runtime emitted five spellings from different code paths (`supporting`, `supports`, `contradicts`, `contradicting`, `context`, `conflicting`), so a consumer keying on one spelling silently dropped citations emitted by another.

**Compatibility is one-directional.** Response payloads always carry a canonical value. Reading an older artifact (V9.8 and earlier) still works: the legacy spellings `supports`, `contradicts` and `context` are accepted on input and collapse onto `supporting`, `contradicting` and `contextual`. Committed evidence files under `models/frozen/*/evidence/` are historical records and were deliberately **not** rewritten.

### Joint binary proofs

A resolved NOUL answer may contain an optional `joint_proof` instead of individually decisive `citations`. The proof object contains `method: "bounded_binary_sat_v1"`, the Boolean `conclusion`, and two to ten complete `premises` with original source IDs, SHA-256 digests, and exact trimmed excerpts. Each premise has `polarity: "contextual"`: the set establishes the conclusion, not each record alone. The proof is sufficient but not necessarily minimal. Clients must keep the premises together and must not convert them into independent votes. `probabilities` is empty, `calibration_status` is `uncalibrated`, and `action_authorized` is always false. The confidence is conditional on the supported formalization and accepted premises, not a calibrated estimate of source accuracy. The existing four citation polarity values and ordinary answer format are unchanged. Transport sanitization that changes a participating source invalidates the joint proof.

The optional `consistency_context` lists records removed by a bounded deletion pass after the original complete evidence set was found consistent and sufficient. Each removal requires a new proof of the same conclusion. The two lists are disjoint and contain at most ten records in total. All records remain provenance-bound, including context: modification of a removed record invalidates the response. The reduction preserves sufficiency, not a guarantee of globally minimum cardinality; search exhaustion retains the candidate.

New joint proofs bind the exact trimmed NOUL query in `proposition`. A separate bounded model enumerator evaluates the parsed formula trees without CNF compilation or DPLL. It requires a consistent model of the claimed conclusion and excludes every countermodel within its completed search. Both the reduced proof and the complete checked set must pass. REST and MCP additionally require the original question, the complete accepted source-ID set, and the source provenance to agree. Missing query binding, logical disagreement or verification budget exhaustion invalidates the joint answer. The independent algorithm shares the natural-language parser and identity rules; this is logical cross-checking, not independent linguistic interpretation or authentication of the sources.

### Joint conflict diagnostics

Parenthesized binary expressions must retain their logical grouping. If the complete symbolic parse is unsupported and grouped binary syntax is detected, factual attribution treats the affected record as contextual rather than splitting its alternatives into individual assertions. Open-world evaluation returns UNKNOWN with `grouped_binary_scope_unverified` instead of lexical or neural inference from flattened clauses. For the complete eligible joint set, Decisions also prevents individually addressed records from overriding that abstention. This guard is conservative and can reduce coverage on mixed or unsupported syntax; it does not claim an inconsistency or provide a proof certificate.

Natural group negation is supported in the explicit forms `It is not true that (...)` and `Não é verdade que (...)`. These prefixes negate the complete parenthesized formula, including nested groups; they do not negate each conjunct independently. The parser requires the group to close the entire negated subexpression and rejects trailing connectors with ambiguous scope. Both the Rust symbolic interpreter and independent Python language verifier reconstruct this operation as Boolean negation. Ungrouped natural negation and other paraphrases are not part of this extended grammar.

Explicit material implication is supported in the forms `If (A) then (B)` and `Se (A) então (B)`, where both operands must be fully parenthesized supported binary formulas. The interpreter represents implication as `not A or B`, without asserting either operand independently. Given a consistent complete eligible record set, it supports modus ponens and contraposition, but does not infer A merely from B or infer not B merely from not A. Malformed or ambiguous grouped conditionals cannot fall back to flattened factual assertions. Normative, uncertain, causal and ungrouped interpretations remain outside this extension. The independent Python verifier reconstructs the same postfix Boolean representation from the original text.

Infix grouped conditions distinguish `(A) only if (B)` / `(A) somente se (B)` (A implies B), `(A) if (B)` / `(A) se (B)` (B implies A), and `(A) if and only if (B)` / `(A) se e somente se (B)` (both directions). Both operands may be supported atomic or compound formulas. Before expanding each biconditional, the parser computes the exact expanded postfix size and rejects expansions exceeding 512 tokens, preventing unbounded recursive duplication. The certificate lowers the biconditional to a conjunction of the two implications, retaining the existing postfix format. Neither operand is independently asserted. Ambiguous trailing operators, missing grouping and malformed connectors are rejected. The independent Python interpreter reconstructs these directions and applies the same expansion limit. Multiple eligible rules may jointly entail a conclusion, but omitted necessary premises cannot be replaced by an assumed fact. An equivalent disjunction does not establish its individual alternatives. Existing CNF, solver, depth and total certificate bounds still apply independently.

An individually attributed record cannot override a proven inconsistency in the complete eligible binary-formula set. The consistency check also runs when direct supporting or contradicting citations exist, subject to the existing complete-inventory, shared-subject, temporal-scope, injection and replacement-verification guards. A verified inconsistent subset yields `UNKNOWN`, a null answer, empty probabilities, and a joint conflict diagnostic rather than a Boolean conclusion. If the bounded primary solver reports inconsistency but independent certification cannot establish the diagnostic, the engine abstains without a certificate. Consistent sets retain the existing individual attribution path; cross-record entailment still applies only when no individual record addresses the proposition. This does not extend the supported binary grammar or guarantee detection of contradictions outside the bounded complete-set scope.

If the complete parse fails, a separate conservative guard can check an interpretable proper subset of a set of three to ten records. It selects only whole records that satisfy the existing identified binary grammar and factual-scope restrictions; it never extracts a usable sentence from an otherwise unsupported record. If the bounded solver and independent tree enumerator agree that the selected subset is inconsistent, the open-world evaluator abstains with `partial_binary_inconsistency`. Decisions preserves this abstention within its existing complete eligible-set guards. No Boolean polarity, proof or full-set conflict certificate is emitted: the excluded context was not formally verified, and could contain qualifications. A consistent subset alone does not authorize a conclusion about the complete set. This guard does not support arbitrary partial-language entailment.

An abstained NOUL answer may include `joint_conflict` with method `bounded_binary_conflict_v1`, the exact `proposition`, the independently verified inconsistent subset `conflicting_records`, and optional `checked_context` for other examined records. The union covers the complete accepted set (two to ten unique records). Each citation retains contextual polarity, complete trimmed excerpt, original ID and digest. The subset can contain one internally inconsistent record and is not guaranteed minimal. Neither the diagnosis nor the context implies a query polarity: the answer remains null, state `UNKNOWN`, probabilities empty and authorization false. REST and MCP independently verify the claimed subset and source provenance against the request. Failure removes the diagnosis without resolving the question.

### Portable logical certificate

For joint results with at most twelve distinct Boolean atoms and 512 total formula tokens, `logical_certificate` exports `format: "alr_postfix_truth_table_v1"`, the exact proposition, the Boolean conclusion (null for conflict), the selected record count, ordered source-ID/source-digest/excerpt-digest bindings, and the formalized query and records. Atoms carry the normalized subject tokens and positive/negative property labels. The signed one-based integer token `n` refers to atom `n` positively; `-n` negates it. Postfix `and` and `or` consume two operands; `not` consumes one. Multiple sentences from one record are conjoined. Selected premises precede checked context, and retired records never enter the formulas. Runtime verification reconstructs the certificate and requires exact equality in addition to its existing logical and provenance checks. Older serialized proofs may deserialize but require regeneration when a certificate is now expected. Larger supported proofs keep the existing bounded logical verifier and omit the portable certificate.

To check a saved response without the ALR binary or its parser:

```sh
python scripts/verify_logical_certificate.py response.json --question q --proposition "The card 101 is active"
```

For an individual answer JSON, omit `--question`. The standard-library checker validates certificate structure and excerpt/ID bindings, enumerates every assignment, requires a nonempty consistent model set and excludes countermodels for entailment, or proves no satisfying assignment exists for the selected conflict subset. It returns a nonzero exit code on missing or invalid certificates. By default it checks the **supplied formalization** only (`verified_language_translation: false`). Add `--strict-language` to independently reconstruct the query and each cited record using the separate restricted English/Portuguese parser in `scripts/verify_binary_language.py`. This mode compares the signed atoms (including entity tokens and property labels) and exact postfix structure, rejects unused atoms and refuses unsupported or ambiguous syntax instead of guessing. It covers identified copular binary states, explicit groups and group negation, homogeneous connectors and unambiguous shared predicates; it is deliberately narrower than ALR's grammar. A successful strict check sets `verified_language_translation: true`. Neither mode authenticates original sources, trust, replacement history, temporal eligibility or completeness of the submitted request. Coherently changing the source text and its formalization can still evade checks without independently supplied source material. `logical-certificate-fixtures.json` contains actual Rust exports tested in both modes in CI.

### External source-request binding

For a stronger check, keep the original request independently of the response and pass its file to the verifier:

```sh
python scripts/verify_logical_certificate.py response.json --question q --proposition "The card 101 is active" --source-request original-request.json
```

This implies `--strict-language`. The full-set contract supports requests with two to 64 unique submitted evidence IDs, two to ten remaining nonretired records, and an explicit NOUL proposition in the question map. Every nonretired record must be represented exactly once in the selected premises or checked context; otherwise the verifier rejects the result, even if ALR legitimately filtered a record. It recomputes SHA-256 over the original UTF-8 excerpt (before trimming), checks any supplied source digest, compares the complete trimmed excerpt and source type, URI and trust label, and binds the question ID and proposition. Record order is immaterial. Untrusted records, mixed active subject bindings, and declared subject mismatches against the request ID/name/aliases are rejected. An excerpt altered by sanitization or a transport-modified trust label is not accepted by this strict contract. Duplicate JSON keys and nonstandard JSON constants are rejected when loading either file.

Source-request mode independently checks replacement history before computing the active set. Every declared link must have a unique existing predecessor, verified internal trust labels, matching nonempty URI and subject binding, matching source type and identified atomic property reconstructed by the Python grammar, complete intervals, strictly increasing validity start and publication times, and nondecreasing availability. These constraints rule out cycles and forks without using either Rust traversal algorithm. A successor retires its predecessor only when its validity start, publication and optional retrieval have all occurred by the explicit reference instant. Expiration does not revive an earlier version. The verifier reconstructs the complete ordered replacement witness list, including exact source snapshots and retirement markers, and rejects any discrepancy. Invalid components are rejected rather than retained as ordinary evidence. No nonretired record may be omitted, including future or expired records, so histories requiring additional filtering remain unsupported.

Source-request mode also independently reconstructs `temporal_scope` over the remaining nonretired records using integer nanosecond arithmetic and the standard-library Gregorian calendar. For dated records it requires an explicit reference instant within every complete validity interval, rejects future publication or retrieval, checks the requested maximum evidence age using publication before retrieval, and compares the exact intersection and reference with the certificate's reported scope. Date-only inputs denote midnight UTC; clocks must have explicit UTC or numeric timezone offsets. Signed `unix:` integers and nonnegative bare integer epochs are supported. Unsupported syntax, invalid calendar values, leap seconds, and fractions beyond nine digits are rejected. Untimed sets must declare `basis: "untimed"` and cannot satisfy a maximum-age constraint. The untimed basis is a logical assumption, not proof of real-world simultaneity.

Optionally pass `--source-request-sha256` with an independently obtained lowercase SHA-256 digest of the exact request file bytes. The verifier rejects a mismatch, even for a whitespace-only change. The JSON result distinguishes `verified_formal_consequence`, `verified_language_translation`, `verified_submitted_source_set`, `verified_declared_temporal_scope`, `verified_replacement_history`, and `verified_pinned_request_digest`; `source_request_sha256` is the actual file digest when supplied. The history flag indicates the check ran, including when no replacements were declared. The request digest is only an integrity anchor when obtained through a trusted independent channel. The checker verifies declared temporal scope, historical links and subject bindings, not the truth of timestamps, authorship, or authenticity of trust labels or identities, and does not authorize actions. Other filtered/deduplicated sets remain unsupported. An unsigned hash supplied together with an untrusted request is not a signature. `replacement-certificate-fixtures.json` contains two actual Rust exports with their original requests, checked by the Rust regression and Python verifier.

### Authenticated original request

To authenticate the exact retained request bytes against an independently trusted Ed25519 public key, install the optional dependency in the external verifier environment:

```sh
python -m pip install -r scripts/requirements-signatures.txt
```

The signer uses an existing Ed25519 PEM private key, kept separately from the request and never distributed to verifiers. The signing utility writes a new raw 64-byte detached signature, refuses to overwrite a file, and supports password-protected PEM keys via `--encrypted-key` (interactive password prompt).

```sh
python scripts/sign_certificate_request.py original-request.json --private-key private.pem --signature-out original-request.sig --encrypted-key
```

The verifier obtains the trusted public PEM key independently, not from the request, certificate, or signer-provided response:

```sh
python scripts/verify_logical_certificate.py response.json --question q --proposition "The card 101 is active" --source-request original-request.json --source-request-signature original-request.sig --trusted-public-key trusted-public.pem
```

The signed message is the ASCII domain prefix `ALR\x00decisions-source-request\x00v1\x00` (literal NUL bytes for `\x00`) concatenated with the exact original file bytes, without JSON canonicalization, re-encoding, or hashing before signing. The Ed25519 algorithm is fixed, and cryptographic operations use the pinned `cryptography` library, not a custom implementation. A signature from a different protocol or key, a modified request (including whitespace), an invalid signature length or incomplete signature arguments fails closed. Signature verification happens before decoding the original request. All independent source, language, history, temporal and mathematical checks must still pass. An optional independently pinned request SHA-256 can be required at the same time. Successful CLI results report `verified_request_signature: true` and `signer_key_sha256` (SHA-256 of the 32-byte raw Ed25519 public key); unsigned runs report false and null, respectively. Unsigned verification remains standard-library-only and unchanged in its requirements.

This authenticates the request as signed by the holder of the supplied trusted key, not individual third-party authors or the truth of the submitted evidence. The caller is responsible for trusted key distribution, private-key protection, authority assignment, revocation and rotation. No automatic freshness or replay protection, per-source signatures, key registry, timestamp authority, or action authorization is implied. A previously valid signed request can intentionally be verified again for archival auditing. Never accept a key delivered alongside an untrusted response without independent authentication.

### Individually authenticated evidence

The external verifier can additionally require a detached Ed25519 signature for every submitted evidence record, including retired versions. Use the optional signature dependency described above. Each source signs its own record from the retained request:

```sh
python scripts/sign_certificate_evidence.py original-request.json --evidence-id r0 --private-key source-private.pem --signature-out r0.sig.json --encrypted-key
```

Each output is a JSON object with `format: "alr_evidence_ed25519_v1"` and a `signatures` map keyed by evidence ID. Each value has exactly `key_sha256` (lowercase SHA-256 of the raw 32-byte Ed25519 public key) and `signature_hex` (128 lowercase hexadecimal characters). Collect the individual entries into one map without duplicate IDs. The complete bundle must cover every submitted ID exactly once; additional entries are rejected.

The relying party supplies an independently trusted registry with `format: "alr_evidence_trust_v1"` and a `keys` map keyed by the public-key fingerprint. Each value has `public_key_hex` (64 lowercase hexadecimal characters for the raw Ed25519 key) and `scopes`, a nonempty array of exact objects with `uri`, `subject_id`, `source_type` and `trust_tier` string fields. A signature does not grant authority for any other scope. There is no wildcard, prefix or inferred matching. Supported trust tiers are `verified_internal`, `trusted_external` and `unverified`. The registry and bundle are separate inputs, and neither a certificate nor a submitted record may supply its own trust anchor.

```sh
python scripts/verify_logical_certificate.py response.json --question q --proposition "The card 101 is active" --source-request original-request.json --evidence-signatures evidence-signatures.json --evidence-trust-registry trusted-evidence-keys.json
```

The signed message is `ALR\x00decisions-evidence-record\x00v1\x00` (literal NUL delimiters) followed by the ASCII JSON serialization of the original flat record with lexicographically sorted keys, no separator whitespace, and non-ASCII characters escaped, equivalent to Python `json.dumps(record, ensure_ascii=True, sort_keys=True, separators=(",", ":"), allow_nan=False)`. Supported fields are `id`, `excerpt` (or exactly one alias `text` or `content`), `sha256`, `source_type`, `uri`, `trust_tier`, `subject_id`, `published_at`, `retrieved_at`, `valid_from`, `valid_until` and `supersedes`. All present fields must be strings or null; the four scope fields, ID and text must be explicit nonempty strings. Unknown fields are rejected. Absent and null fields are distinct. Record text, metadata, ID, temporal bounds and replacement declarations are all bound by the signature. JSON object key order is immaterial.

The external verifier requires the complete original evidence inventory, including historical records, and validates every signature and exact key scope before proceeding with the existing source, historical, temporal, linguistic and mathematical checks. Successful output reports `verified_evidence_signatures`, `verified_evidence_signature_count` and the sorted `evidence_signer_key_sha256` list. This mode can be combined with the separate original-request signature and pinned digest. The record signature does not independently bind the overall question or prove that the request includes every record that exists outside the submitted set; authenticate the complete request separately when that binding is required. The registry is an external trust boundary; signatures prove possession of authorized keys, not the truth of statements. Automatic key rotation, revocation, trusted signing time, replay prevention and production transport enforcement are not provided. No private keys belong in the bundle, registry or repository.

### Evidence key lifecycle

For explicit key validity and revocation checks, use an independently trusted registry with `format: "alr_evidence_trust_v2"`. Each key entry retains its exact `public_key_hex` and `scopes` and additionally requires `not_before`, `not_after` and `revoked_at`. The first two are timestamps forming a nonempty half-open interval `[not_before, not_after)`; `revoked_at` is either a timestamp or null. A key is ineligible at the revocation instant and thereafter. Revocation before activation is allowed and prevents the key from becoming eligible. Unused inactive keys may remain in the registry, but malformed entries are rejected.

```sh
python scripts/verify_logical_certificate.py response.json --question q --proposition "The card 101 is active" --source-request original-request.json --evidence-signatures evidence-signatures.json --evidence-trust-registry trusted-evidence-keys-v2.json --evidence-key-verification-time 2026-12-07T00:00:00Z
```

The explicit verification instant is supplied by the relying party through an independent trusted clock or archival policy. It is never taken from the evidence publication, retrieval or validity fields or from the request's reference time. Timestamp comparisons use exact integer nanoseconds. A v2 registry requires this argument; supplying it with a v1 registry is rejected to prevent an accidental downgrade. Successful verification reports `verified_evidence_key_lifecycle: true` and `evidence_key_verification_time`. The legacy v1 registry remains available without lifecycle claims.

Rotation is supported by authorizing a new public key for the appropriate exact scopes and re-attesting the original records with that key. Every submitted record, even a retired predecessor, requires an eligible signer at the supplied verification instant. Historical record timestamps cannot grandfather an expired or revoked key, because the protocol has no independently trusted signing timestamp. This checks eligibility against the supplied registry snapshot; it does not fetch revocation updates, authenticate the clock, prevent rollback to an outdated registry, or manage keys automatically. The relying party must enforce a current trusted registry and clock when performing a live verification. The separate whole-request signature protocol remains unchanged.

### Joint temporal scope

Verified internal sources may declare an explicit `supersedes` predecessor ID. A fully valid linear chain is supported: every link requires identical nonempty source URI and subject binding, identical source type, one complete identified factual binary property, complete validity intervals and strictly later publication and validity start. Availability (the latest of validity start, publication and optional retrieval) must be nondecreasing along the chain. At the explicit `reference_time`, only links whose successors are effective and available are applied. The predecessor is marked stale with `superseded_by:<id>` in its audit flags, even if the successor subsequently expires. The complete submitted connected component is validated first, including future links: missing predecessors, forks, cycles or any ineligible link prevent all replacements in that component and add `replacement_component_rejected` audit flags. Other independent valid components can still apply. Newer publication alone does not replace an older record. Rejected components retain the ordinary evidence eligibility, deduplication and conflict paths. REST requires the existing admin trust permission for verified internal evidence; MCP downgrades caller-claimed trust and therefore cannot apply this replacement contract. REST disables the replacement graph if any participating excerpt is altered during sanitization.

Joint proofs and conflict diagnostics can use the remaining active records after replacement. When any replacement was applied, `replacement_context` contains complete snapshots of all submitted replacement-graph participants (including future or rejected links), sorted by evidence ID, with computed source digests and optional `superseded_by` markers. These snapshots document eligibility, not additional logical premises. Before retirement, an independent root-to-leaf path validator must agree with the original component traversal on every predecessor/successor pair effective at the reference instant. On disagreement no replacement is applied, affected participants receive `replacement_verification_mismatch`, and joint results are withheld. The transport replays selection with its effective trust policy, checks the retirement map against the independent validator, and requires the exact same context, active source-ID set, and original source digests. Missing or altered history invalidates the joint result and preserves UNKNOWN. Both algorithms share timestamp parsing, subject-scope, sanitization and binary-property interpretation; this does not authenticate external facts.

Both `joint_proof` and `joint_conflict` carry `temporal_scope`. `basis: "untimed"` is an explicit logical assumption reserved for sets with no evidence time metadata; it does not establish real-world simultaneity. If any accepted record has time metadata, every record must declare both `valid_from` and `valid_until`, and the request must provide an explicit `reference_time` contained in their common closed interval. `basis: "explicit_validity"` exposes `reference_epoch`, `valid_from_epoch` (latest start) and `valid_until_epoch` (earliest end), in floor UTC epoch seconds, plus optional `reference_nanos`, `valid_from_nanos` and `valid_until_nanos` remainders (0 through 999999999; omitted means zero). Publication and retrieval timestamps cannot substitute for validity intervals and cannot be later than the reference instant. Timezone offsets normalize to UTC. The shared evidence eligibility and joint proof paths preserve up to nine fractional digits with integer arithmetic; fractions beyond nine digits, fractions on incomplete clock times, and leap-second labels are rejected rather than rounded or aliased. Whole-second responses retain their previous shape. Mixed timed and untimed sets, incomplete or incompatible intervals, and missing reference times cannot produce joint proofs or diagnostics. REST and MCP recompute this scope over the complete accepted set, including reduced-out context; a mismatch removes the result and preserves UNKNOWN. Individual evidence eligibility and freshness checks also use exact nanosecond comparisons; individual citation attribution is unchanged.
