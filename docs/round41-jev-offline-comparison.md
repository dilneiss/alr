# Round 41: Offline ALR/JEV comparison protocol

Status: development methodology only. No JEV response has been collected by this
work, and no relative performance claim or scientific qualification follows.
The harness uses the Python standard library and makes no network requests,
reads no credentials, invokes no inference engine and contains no protected gold.

## Collection and freeze

1. Obtain explicit permission for the external collection. Use a new public or
   synthetic development inventory only; do not export private records, existing
   protected evaluation questions, secrets or sealed partitions. An independent
   reviewer should establish the question semantics, expected typed answer,
   decisive evidence and per-record polarity before viewing either response.
2. Freeze the exact inventory file SHA-256 and preserve it separately before
   collecting answers. Both systems must receive the same question, evidence,
   options, scope, time and criteria; provider-specific serialization is allowed
   only if an independently reviewed adapter preserves all semantics. Do not
   show gold, hints or other system outputs to either system. Use a new inventory
   for each development iteration; do not use this comparison as final evidence.
3. Capture both systems externally, only through an explicitly authorized
   process. Use versioned configurations and normalizers, record transport-level
   request and response byte SHA-256 hashes, preserve originals privately in
   the authorized collection environment, and map responses to the normalized
   schema below. Do not infer UNKNOWN from an error, missing answer, unsupported
   output or absence of citations. Do not invent polarity, evidence or latency.
   If a system cannot express a metric with equivalent semantics, use null.
4. Pin both capture file SHA-256 values independently before invoking the
   comparator. A human reviewer must attest that the normalized data accurately
   represents original captures and that the input mapping is equivalent.
   Hashes detect mismatch against an independently held manifest; they are not
   signatures, proof of an external execution or validation of a normalization.
   No private capture bytes need to enter this workspace.

## Inventory JSON

Schema string: `round41-jev-comparison-v1`.
Scope: `public_or_synthetic_development`. A single question per request is
required. The canonical input digest covers the entire request object, including
all evidence, question, options, timestamps, context and constraints. Use
`json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"),
allow_nan=False).encode("utf-8")` and SHA-256 for canonical object digests.
The full inventory and capture file hashes instead cover exact file bytes.

Top-level fields: `schema`, `scope`, `questions` (nonempty list).
Each question object:

- `id`: unique nonempty string; `primitive`: `noul`, `choice` or `score`.
- `request`: object containing `question` (object) and `evidence` (list of
  records, each with unique string `id`); include every relevant input field.
- `request_sha256`: canonical digest of that request.
- `choice_ids`: exact allowed string IDs for Choice (two or more).
- `gold_answer`: object with `state` and `value`. A RESOLVED answer has a
  Boolean Noul value, exact string Choice ID or finite numeric Score value.
  UNKNOWN and CONFLICTING_EVIDENCE require null value and are distinct.
- `decisive_ids`: reviewed list of unique request evidence IDs needed for the
  answer. Empty means no recall denominator; it does not mean perfect recall.
- `gold_polarity`: reviewed evidence-ID-to-relation map, relative to the gold
  answer, with supporting, contradicting or contextual values. Unreviewed
  evidence must be omitted from the map rather than assigned a default.

## Capture JSON

Both systems use one capture file each, with schema and scope as above.
Top-level fields:

- `system`: `alr` or `jev`; `authorized_external_capture`: true (collector
  attestation); `inventory_sha256`: frozen inventory file hash.
- `version`, `capture_id`, `normalizer_version`, `capture_protocol_version`:
  nonempty non-sensitive identifiers. Use the exact externally observed JEV
  service/API/model version; if unverifiable, report that limitation and do
  not treat the comparison as version-qualified. Avoid rolling aliases.
- `configuration_sha256`, `normalizer_sha256`, `capture_protocol_sha256`:
  lowercase 64-hex digests of frozen configuration, adapter and collection
  procedure; hash sanitized config and never include credentials.
- ALR also requires `binary_sha256`, `model_sha256`, `source_sha256` binding
  the precise executable, candidate and source snapshot.
- `contracts`: object with all four keys:
  `answer` = `typed_answer_v1` or null;
  `grounding` = `request_evidence_ids_v1` or null;
  `polarity` = `relation_to_returned_answer_v1` or null;
  `latency` = null or object with boundary, clock, warmup, input_transport,
  environment_class (nonempty strings), batch_size = concurrency = repetitions
  = 1, aggregation = `single_observation`. Both timing descriptions must
  match exactly; e.g. remote end-to-end versus local compute-only is not
  equivalent. Report platform/network variation as a limitation even when
  protocols match. No speedup or intrinsic efficiency is inferred.
- `rows`: one unique row for every question including failures. Each has
  `id`, `request_sha256` (canonical input hash), `status` (ok, failed,
  unsupported or not_captured), `response` and `response_sha256` (canonical
  digest of response, including the literal null when absent). For ok rows,
  `external_request_sha256` and `external_response_sha256` must be captured
  original byte digests, attested by the collector; they are not independently
  verified by this offline harness.

A successful normalized response contains exactly these four fields:

```json
{
  "answer": {"state": "RESOLVED", "value": true},
  "citations": ["e1"],
  "polarity": {"e1": "supporting"},
  "latency_ms": 12.5
}
```

Each field may be null when not measured. Empty citations or polarity are
explicit observations, distinct from null. Citations must identify exact input
records; retain unsupported IDs as invalid IDs, never silently repair them.
Polarity can refer only to cited records. Failed, unsupported and not_captured
rows must use null response. Never encode transport failure as a typed answer.

## Execute locally

```text
python -B scripts/v9_9_3_compare_jev_round41.py --self-test
python -B scripts/v9_9_3_compare_jev_round41.py --authorized-import --inventory inventory.json --inventory-sha256 FROZEN_INVENTORY_SHA --alr alr_capture.json --alr-sha256 FROZEN_ALR_SHA --jev jev_capture.json --jev-sha256 FROZEN_JEV_SHA --output round41-comparison.json
```

Replace placeholders with independently preserved file SHA-256 values. The
harness refuses to overwrite an existing report. No external import should
be run without actual authorization; the flag and manifest are attestations,
not authorization mechanisms or credential checks.

## Interpretation

The report retains question IDs, capture statuses, input and normalized response
digests, attested original byte digests and pinned source identities. Every
metric uses the same paired question subset for the two systems. Unsupported
or failed observations stay null and the paired denominator is reported.
Summaries are also grouped by primitive.

- Exact accuracy uses typed equality without fuzzy matching or tolerance;
  numerical Score equality permits equal integer/float values. Conflict is
  never conflated with UNKNOWN.
- UNKNOWN recall, precision and unexpected UNKNOWN rate expose abstention
  behavior independently of exact accuracy; denominator zero produces null.
- Grounding reports decisive evidence recall and invalid citation rate.
  Evidence-ID overlap is not semantic entailment, so recall alone does not
  establish evidence grounding quality.
- Polarity is compared only when both answers are gold-exact and both systems
  provide equivalent evidence IDs and attribution semantics. Report coverage,
  correct over reviewed gold slots (missing counts as not correct), and correct
  over observed reviewed slots (missing excluded). A wrong answer may reverse
  answer-relative polarity; do not compare such polarity against gold or hide
  the conditional denominator. Unreviewed assignments are separately counted.
- Latency is measured per question and summarized by median on matched
  protocols only. This measures the specified boundary, not a hardware-normalized
  runtime benchmark.

This is a paired diagnostic, not a leaderboard or a statistical significance
test. Paired coverage and failed captures must accompany any accuracy claim;
a small common subset can be selectively biased. No mandatory gate is filled.
A JEV adapter, real authorized captures, external identity verification and
independent inventory/normalizer review remain prerequisites to an empirical
comparison. The harness cannot prove that a collector's attestations are true.
